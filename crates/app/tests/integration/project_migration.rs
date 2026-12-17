use crate::common;

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use app::{AppHandle, HistoryQuery, ProjectLocation, RunOutcome, SettingsPatch, WorkspacePath};
use serde_json::{Value, json};
use tempfile::TempDir;

struct ScriptedResponse {
    chunks: Vec<String>,
    unauthorized_body: Option<String>,
}

impl ScriptedResponse {
    fn sse(chunks: Vec<String>) -> Self {
        Self {
            chunks,
            unauthorized_body: None,
        }
    }

    fn unauthorized(body: &str) -> Self {
        Self {
            chunks: Vec::new(),
            unauthorized_body: Some(body.to_owned()),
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
                    if let Some(body) = response.unauthorized_body {
                        let header = format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        if stream.write_all(header.as_bytes()).is_err() {
                            return;
                        }
                        drop(stream.flush());
                        return;
                    }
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

fn sse_data(payload: Value) -> String {
    format!("data: {payload}\n\n")
}

fn sse_text_response(text: &str) -> ScriptedResponse {
    ScriptedResponse::sse(vec![
        sse_data(json!({
            "id": "chatcmpl-text",
            "choices": [{
                "index": 0,
                "delta": { "content": text },
                "finish_reason": null
            }]
        })),
        sse_data(json!({
            "id": "chatcmpl-text",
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
            "maxOutputTokens": 4096,
            "reasoningEfforts": { "high": "high" }
        }]
    })
}

async fn configure_provider(handle: &AppHandle, base_url: &str) {
    let current = handle.settings().await.expect("read settings");
    let setting = provider_setting(base_url);
    let patch = SettingsPatch::default().with_value("providers", Value::Array(vec![setting]));
    handle
        .update_settings(current.revision().clone(), patch)
        .await
        .expect("update provider settings");
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/project_migration/legacy")
}

fn copy_directory(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create target");
    for entry in std::fs::read_dir(source).expect("read fixture") {
        let entry = entry.expect("fixture entry");
        let destination = target.join(entry.file_name());
        if entry.file_type().expect("fixture type").is_dir() {
            copy_directory(&entry.path(), &destination);
        } else {
            std::fs::copy(entry.path(), destination).expect("copy fixture file");
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct MetadataSnapshot {
    length: u64,
    modified: Option<SystemTime>,
    readonly: bool,
    mode: u32,
    inode: u64,
    device: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct FileSnapshot {
    bytes: Vec<u8>,
    metadata: MetadataSnapshot,
}

#[derive(Debug, PartialEq, Eq)]
struct TreeSnapshot {
    files: BTreeMap<String, FileSnapshot>,
    directories: BTreeMap<String, MetadataSnapshot>,
}

fn snapshot_tree(root: &Path) -> TreeSnapshot {
    let mut files = BTreeMap::new();
    let mut directories = BTreeMap::new();
    collect_tree(root, root, &mut files, &mut directories);
    TreeSnapshot { files, directories }
}

fn metadata_snapshot(metadata: &std::fs::Metadata) -> MetadataSnapshot {
    #[cfg(unix)]
    let (mode, inode, device) = (metadata.mode(), metadata.ino(), metadata.dev());
    #[cfg(not(unix))]
    let (mode, inode, device) = (0, 0, 0);
    MetadataSnapshot {
        length: metadata.len(),
        modified: metadata.modified().ok(),
        readonly: metadata.permissions().readonly(),
        mode,
        inode,
        device,
    }
}

fn collect_tree(
    root: &Path,
    directory: &Path,
    files: &mut BTreeMap<String, FileSnapshot>,
    directories: &mut BTreeMap<String, MetadataSnapshot>,
) {
    for entry in std::fs::read_dir(directory).expect("read tree") {
        let entry = entry.expect("tree entry");
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("relative")
            .to_string_lossy()
            .replace('\\', "/");
        let metadata = entry.metadata().expect("tree metadata");
        if entry.file_type().expect("tree type").is_dir() {
            directories.insert(relative, metadata_snapshot(&metadata));
            collect_tree(root, &path, files, directories);
        } else {
            files.insert(
                relative,
                FileSnapshot {
                    bytes: std::fs::read(&path).expect("read tree file"),
                    metadata: metadata_snapshot(&metadata),
                },
            );
        }
    }
}

const ENTITY: &str = "<entity id=\"linxiao\" kind=\"character\" name=\"林霄\">\n  <alias>Lin Xiao</alias>\n  <summary>雨夜客栈的旅人</summary>\n  <variant id=\"default\" name=\"少年\">\n    <desc>黑发微乱，穿青色布衣。</desc>\n    <media id=\"portrait\" src=\"media/imports/portrait.png\" name=\"正面照\" />\n  </variant>\n</entity>\n";

const NODE: &str = "<text-gen id=\"scene-01\" name=\"雨夜客栈开场旁白\">\n  <params provider=\"studio\" model=\"script-preview\" />\n  <prompt>雨夜客栈开场的旁白，第一人称，克制而紧张。</prompt>\n</text-gen>\n";

const IMAGE_NODE: &str = "<image-gen id=\"rainy-night-inn\" name=\"雨夜客栈全景\">\n  <params provider=\"studio\" model=\"poster-preview\" />\n  <prompt>rainy night inn, warm windows, wet stone street, cinematic wide shot</prompt>\n</image-gen>\n";

const DOC: &str = "---\nid: opening\nkind: script\nname: 雨夜客栈开场\n---\n\n## 开场旁白 {#s01}\n\n雨落在青石板上，像有人在门外数着更漏。\n";

const CANVAS: &str = "{\"openflowCanvas\":true,\"version\":3,\"id\":\"main\",\"name\":\"雨夜客栈\",\"layout\":{\"scene-01\":{\"position\":{\"x\":120,\"y\":80}},\"rainy-night-inn\":{\"position\":{\"x\":520,\"y\":80}}},\"nodes\":[{\"id\":\"note-1\",\"type\":\"note\",\"position\":{\"x\":120,\"y\":80},\"data\":{\"text\":\"雨夜客栈开场\"}},{\"id\":\"portrait-1\",\"type\":\"media\",\"position\":{\"x\":520,\"y\":80},\"data\":{\"src\":\"media/imports/portrait.png\",\"label\":\"雨夜客栈全景\"}}]}\n";

#[tokio::test]
async fn migration_replays_reads_imports_writes_and_checkpoints_without_touching_the_source() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let before = snapshot_tree(&source);

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-ls", "ls", json!({"path": "legacy/"})),
        sse_tool_call_response(
            "call-read-canvas",
            "read",
            json!({"path": "legacy/Canvas.json"}),
        ),
        sse_tool_call_response(
            "call-read-doc",
            "read",
            json!({"path": "legacy/assets/text-node/content.md"}),
        ),
        sse_tool_call_response(
            "call-denied-write",
            "write",
            json!({
                "path": "legacy/Canvas.json",
                "content": "{}",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-denied-import",
            "write",
            json!({
                "path": "media/imports/agents.md",
                "sourcePath": "legacy/.agent/AGENTS.md",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-entity",
            "write",
            json!({
                "path": "entities/linxiao.xml",
                "content": ENTITY,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-media",
            "write",
            json!({
                "path": "media/imports/portrait.png",
                "sourcePath": "legacy/assets/image-node/portrait.png",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-import-adopted-media",
            "write",
            json!({
                "path": "media/imports/adopted.png",
                "sourcePath": "legacy/assets/image-node/adopted.png",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-node",
            "write",
            json!({
                "path": "canvases/main/nodes/scene-01.xml",
                "content": NODE,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-node-image",
            "write",
            json!({
                "path": "canvases/main/nodes/rainy-night-inn.xml",
                "content": IMAGE_NODE,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-doc",
            "write",
            json!({
                "path": "docs/opening.md",
                "content": DOC,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-canvas",
            "write",
            json!({
                "path": "canvases/main/canvas.json",
                "content": CANVAS,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-import-adopted-text",
            "write",
            json!({
                "path": "media/imports/opening.md",
                "sourcePath": "legacy/assets/text-node/output.md",
                "expectedRevision": null
            }),
        ),
        sse_text_response(
            "Migrated 1 canvas from `legacy/Canvas.json`, 1 entity, 2 generation nodes, 1 doc and 2 media files. The edge from text-node to image-node had no recoverable data meaning and is reported for the user.\n\n```json\n{\"adoptedOutputs\":[{\"node\":\"rainy-night-inn\",\"source\":\"media/imports/adopted.png\",\"kind\":\"media\"},{\"node\":\"scene-01\",\"source\":\"media/imports/opening.md\",\"kind\":\"text\"}]}\n```\n",
        ),
    ]);
    let (_app, handle) = common::start_app(&temp).await;
    configure_provider(&handle, &server.base_url).await;

    let refusal = handle
        .open_project(ProjectLocation::new(source.clone()))
        .await
        .expect_err("legacy project must be refused");
    assert_eq!(refusal.code().as_str(), "project_model.legacy_project");
    let inspection = handle
        .inspect_legacy_project(&source)
        .await
        .expect("inspect legacy")
        .expect("legacy project");
    assert_eq!(inspection.canvas_count(), 1);

    let migration = handle
        .start_legacy_migration(&source, &target)
        .await
        .expect("start migration");
    let (project, _session, task) = migration.into_parts();
    assert_eq!(
        project
            .directory()
            .canonicalize()
            .expect("project directory"),
        target.canonicalize().expect("target directory")
    );
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(30), task.result()).await;
    let outcome = outcome
        .expect("migration outcome timeout")
        .expect("migration outcome");
    assert_eq!(outcome.run(), &RunOutcome::Completed, "agent run completed");
    let validation = outcome.validation();
    assert!(
        validation.is_clean(),
        "diagnostics {:?} media {:?}",
        validation.diagnostics(),
        validation.unresolved_media()
    );
    assert!(
        outcome
            .report()
            .is_some_and(|report| report.contains("Migrated 1 canvas"))
    );
    assert_eq!(
        outcome.adoptions().len(),
        2,
        "both adopted outputs are listed"
    );

    let imported =
        std::fs::read(target.join("media/imports/portrait.png")).expect("imported media");
    let original =
        std::fs::read(fixture_root().join("assets/image-node/portrait.png")).expect("source media");
    assert_eq!(imported, original);
    let adopted_media =
        std::fs::read(fixture_root().join("assets/image-node/adopted.png")).expect("adopted media");
    let adopted_text =
        std::fs::read(fixture_root().join("assets/text-node/output.md")).expect("adopted text");
    assert_eq!(
        std::fs::read(target.join("media/imports/adopted.png")).expect("imported adopted media"),
        adopted_media
    );
    assert_eq!(
        std::fs::read(target.join("media/imports/opening.md")).expect("imported adopted text"),
        adopted_text
    );
    for path in [
        "entities/linxiao.xml",
        "canvases/main/nodes/scene-01.xml",
        "canvases/main/nodes/rainy-night-inn.xml",
        "docs/opening.md",
        "canvases/main/canvas.json",
    ] {
        assert!(
            target.join(path).exists(),
            "{path} should be written into the new project"
        );
    }

    let requests = server.recorded_requests();
    assert!(
        requests
            .iter()
            .any(|request| request.contains("Project migration guide"))
    );
    assert!(
        requests
            .iter()
            .any(|request| request.contains("雨夜客栈 · 开场旁白"))
    );
    assert!(
        requests
            .iter()
            .any(|request| request.contains("agent.migration_source_read_only"))
    );
    assert!(
        requests
            .iter()
            .any(|request| request.contains("agent.migration_media_source_invalid"))
    );
    assert!(
        requests
            .iter()
            .any(|request| request.contains("legacy/assets/")),
        "listing the legacy mount shows its directories"
    );

    let commit = handle
        .complete_legacy_migration(&outcome, false)
        .await
        .expect("complete migration");
    assert!(commit.is_some(), "a manual migration checkpoint is created");
    let history = handle
        .project_history(HistoryQuery::new(50))
        .expect("history handle")
        .result()
        .await
        .expect("history page");
    assert!(
        history
            .entries()
            .iter()
            .any(|entry| entry.commit().message().contains("Legacy migration"))
    );

    let media_record: Value = serde_json::from_slice(
        &std::fs::read(target.join("canvases/main/results/rainy-night-inn.json")).expect("media output record"),
    )
    .expect("parse media output record");
    assert_eq!(media_record["version"], json!(2));
    assert_eq!(media_record["node"], json!("rainy-night-inn"));
    let hash = blake3::hash(&adopted_media).to_hex().to_string();
    let prefix = hash.get(..12).expect("hash prefix");
    let media_source = format!("media/outputs/rainy-night-inn-{prefix}.png");
    assert_eq!(media_record["src"], json!(media_source));
    assert_eq!(
        std::fs::read(target.join(media_source)).expect("adopted media bytes"),
        adopted_media
    );
    assert_eq!(
        std::fs::read(target.join("canvases/main/results/scene-01.md")).expect("adopted text output"),
        adopted_text
    );
    assert!(!target.join("canvases/main/results/scene-01.json").exists());
    assert!(!target.join("canvases/main/results/rainy-night-inn.md").exists());
    let snapshot = handle.semantic_snapshot().expect("semantic snapshot");
    let main_scope = app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("main"));
    let media_node = app::NodeKey::new(
        main_scope.clone(),
        app::SymbolId::parse("rainy-night-inn").expect("media node"),
    );
    let text_node = app::NodeKey::new(
        main_scope,
        app::SymbolId::parse("scene-01").expect("text node"),
    );
    assert_eq!(
        snapshot.core().freshness_in(&media_node),
        Some(app::Freshness::UnverifiedOutput)
    );
    assert_eq!(
        snapshot.core().freshness_in(&text_node),
        Some(app::Freshness::UnverifiedOutput)
    );
    let task_records = target.join(".openflow/tasks");
    if let Ok(entries) = std::fs::read_dir(task_records) {
        assert_eq!(entries.count(), 0, "no remote task record is restored");
    }

    let after = snapshot_tree(&source);
    assert_eq!(before.directories, after.directories);
    assert_eq!(before.files, after.files);
    assert_eq!(server.count(), 14);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_outcome_polls_without_a_tokio_runtime() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let server =
        FakeProviderServer::start(vec![sse_text_response("Migrated the legacy project.\n")]);
    let (_app, handle) = common::start_app(&temp).await;
    configure_provider(&handle, &server.base_url).await;
    let migration = handle
        .start_legacy_migration(&source, &target)
        .await
        .expect("start migration");
    let (_project, _session, task) = migration.into_parts();
    let outcome = std::thread::spawn(move || futures::executor::block_on(task.result()))
        .join()
        .expect("the migration outcome must not panic outside the Tokio runtime")
        .expect("migration outcome");
    assert_eq!(outcome.run(), &RunOutcome::Completed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_provider_unauthorized_is_reported() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let server = FakeProviderServer::start(vec![ScriptedResponse::unauthorized(
        "{\"error\":{\"message\":\"invalid api key\",\"type\":\"authentication_error\"}}",
    )]);
    let (_app, handle) = common::start_app(&temp).await;
    configure_provider(&handle, &server.base_url).await;
    let migration = handle
        .start_legacy_migration(&source, &target)
        .await
        .expect("start migration");
    let (_project, _session, task) = migration.into_parts();
    let outcome = std::thread::spawn(move || futures::executor::block_on(task.result()))
        .join()
        .expect("the migration outcome must not panic outside the Tokio runtime")
        .expect("migration outcome");
    let RunOutcome::Failed(error) = outcome.run() else {
        panic!(
            "the provider rejection must fail the run: {:?}",
            outcome.run()
        );
    };
    assert_eq!(error.code(), "agent.provider_error");
    let diagnostics = outcome.validation().diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code() == "providers.unauthorized"),
        "the provider error must be reported: {diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code() == "app.migration_run_incomplete"),
        "the generic incomplete diagnostic must remain: {diagnostics:?}"
    );
}

#[tokio::test]
async fn migration_rejects_a_source_that_is_not_legacy() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("plain");
    let target = temp.path().join("migrated");
    std::fs::create_dir_all(&source).expect("source");
    std::fs::write(source.join("notes.txt"), "not a legacy project").expect("write");
    let (_app, handle) = common::start_app(&temp).await;
    assert!(
        handle
            .inspect_legacy_project(&source)
            .await
            .expect("inspect")
            .is_none()
    );
    match handle.start_legacy_migration(&source, &target).await {
        Ok(_) => panic!("a non-legacy source must be rejected"),
        Err(error) => assert_eq!(error.code().as_str(), "app.project_not_legacy"),
    }
}

#[tokio::test]
async fn migration_rejects_a_target_inside_the_source() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = source.join("migrated");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let before = snapshot_tree(&source);
    let (_app, handle) = common::start_app(&temp).await;
    match handle.start_legacy_migration(&source, &target).await {
        Ok(_) => panic!("a target inside the legacy source must be rejected"),
        Err(error) => assert_eq!(error.code().as_str(), "app.invalid_project_location"),
    }
    assert_eq!(before, snapshot_tree(&source));
}

#[tokio::test]
async fn strict_open_refuses_legacy_markers_without_writing() {
    let temp = TempDir::new().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (active, _) = common::create_semantic_project(&handle, &temp, "active").await;
    let epoch = handle.project_epoch().expect("epoch");
    let snapshot_version = handle.semantic_snapshot().expect("snapshot").version();
    let registered = handle
        .list_projects()
        .await
        .expect("registered projects")
        .into_iter()
        .map(|project| project.directory().to_path_buf())
        .collect::<Vec<_>>();
    for (name, canvas) in [
        (
            "toonflow",
            br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#,
        ),
        (
            "openflow",
            br#"{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#,
        ),
    ] as [(&str, &[u8]); 2]
    {
        let source = temp.path().join(name);
        std::fs::create_dir_all(source.join("canvases")).expect("canvases");
        std::fs::write(source.join("canvases/Canvas.json"), canvas).expect("canvas");
        let before = snapshot_tree(&source);
        let error = handle
            .open_project(ProjectLocation::new(source.clone()))
            .await
            .expect_err("legacy project is refused");
        assert_eq!(error.code().as_str(), "project_model.legacy_project");
        assert_eq!(before, snapshot_tree(&source));
        let error = handle
            .open_project(ProjectLocation::new(source.clone()))
            .await
            .expect_err("refused root keeps no lease");
        assert_eq!(error.code().as_str(), "project_model.legacy_project");
        assert_eq!(
            handle
                .list_projects()
                .await
                .expect("projects")
                .into_iter()
                .map(|project| project.directory().to_path_buf())
                .collect::<Vec<_>>(),
            registered
        );
        assert_eq!(
            handle
                .subscribe()
                .0
                .project()
                .expect("active project")
                .directory(),
            active.directory()
        );
        assert_eq!(
            handle.project_epoch().expect("epoch").project(),
            epoch.project()
        );
        assert_eq!(
            handle.semantic_snapshot().expect("snapshot").version(),
            snapshot_version
        );
    }
    let plain = temp.path().join("plain");
    std::fs::create_dir_all(&plain).expect("plain");
    std::fs::write(plain.join("data.json"), br#"{"value":true}"#).expect("data");
    let before = snapshot_tree(&plain);
    let error = handle
        .open_project(ProjectLocation::new(plain.clone()))
        .await
        .expect_err("arbitrary directory is not a project");
    assert_eq!(error.code().as_str(), "project_model.unsupported_project");
    assert_eq!(before, snapshot_tree(&plain));
    assert_eq!(
        handle
            .list_projects()
            .await
            .expect("projects")
            .into_iter()
            .map(|project| project.directory().to_path_buf())
            .collect::<Vec<_>>(),
        registered
    );
    assert_eq!(
        handle
            .subscribe()
            .0
            .project()
            .expect("active project")
            .directory(),
        active.directory()
    );
    assert_eq!(
        handle.project_epoch().expect("epoch").project(),
        epoch.project()
    );

    std::fs::write(
        active.directory().join("canvases/old.json"),
        br#"{"openflowCanvas":true,"nodes":[],"edges":[]}"#,
    )
    .expect("legacy canvas");
    let legacy_canvas = WorkspacePath::parse("canvases/old.json").expect("path");
    let error = handle
        .open_semantic_canvas(&legacy_canvas)
        .await
        .expect_err("legacy canvas file is refused");
    assert_eq!(error.code().as_str(), "project_model.legacy_project");
    handle
        .open_semantic_canvas(&WorkspacePath::parse("canvases/main/canvas.json").expect("path"))
        .await
        .expect("valid canvas still opens");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn migration_requires_a_text_model_before_creating_the_target() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let (_app, handle) = common::start_app(&temp).await;
    match handle.start_legacy_migration(&source, &target).await {
        Ok(_) => panic!("a migration without a configured model must be rejected"),
        Err(error) => assert_eq!(error.code().as_str(), "app.model_unavailable"),
    }
    assert_eq!(
        std::fs::read_dir(&target)
            .expect("target directory")
            .count(),
        0,
        "the target project must not be created before a model is available"
    );
    assert!(
        handle.subscribe().0.project().is_none(),
        "no project may be created or switched to"
    );
}

#[tokio::test]
async fn migration_report_without_canvas_paths_requires_explicit_confirmation() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let server = FakeProviderServer::start(vec![sse_text_response(
        "The migration stopped without a usable report.\n\n```json\n{\"adoptedOutputs\":[{\"node\":\"scene-01\"\n```\n",
    )]);
    let (_app, handle) = common::start_app(&temp).await;
    configure_provider(&handle, &server.base_url).await;
    let migration = handle
        .start_legacy_migration(&source, &target)
        .await
        .expect("start migration");
    let (_project, _session, task) = migration.into_parts();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(30), task.result())
        .await
        .expect("migration outcome timeout")
        .expect("migration outcome");
    assert_eq!(outcome.run(), &RunOutcome::Completed);
    let validation = outcome.validation();
    assert!(
        validation.is_clean(),
        "no blocking diagnostics are expected: {:?}",
        validation.diagnostics()
    );
    assert!(
        validation
            .omissions()
            .iter()
            .any(|omission| omission.code() == "app.migration_report_invalid"),
        "a malformed adoption block must be reported"
    );
    assert!(
        validation
            .omissions()
            .iter()
            .any(|omission| omission.code() == "app.migration_no_output"),
        "a turn that writes no project files must be reported"
    );
    assert!(
        validation.omissions().iter().any(|omission| omission.code()
            == "app.migration_canvas_unreported"
            && omission.path() == "Canvas.json"),
        "an unreported legacy canvas must be listed"
    );
    match handle.complete_legacy_migration(&outcome, false).await {
        Ok(_) => panic!("omissions must not be confirmed implicitly"),
        Err(error) => assert_eq!(error.code().as_str(), "app.migration_omissions_unconfirmed"),
    }
    handle
        .complete_legacy_migration(&outcome, true)
        .await
        .expect("explicit confirmation completes the migration");
}

#[tokio::test]
async fn migration_completion_rejects_a_different_active_project() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-project");
    let target = temp.path().join("migrated-project");
    copy_directory(&fixture_root(), &source);
    std::fs::create_dir_all(&target).expect("target directory");
    let server = FakeProviderServer::start(vec![sse_text_response(
        "Migrated 1 canvas from `legacy/Canvas.json`.",
    )]);
    let (_app, handle) = common::start_app(&temp).await;
    configure_provider(&handle, &server.base_url).await;
    let migration = handle
        .start_legacy_migration(&source, &target)
        .await
        .expect("start migration");
    let (_project, _session, task) = migration.into_parts();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(30), task.result())
        .await
        .expect("migration outcome timeout")
        .expect("migration outcome");
    common::create_semantic_project(&handle, &temp, "other-project").await;
    match handle.complete_legacy_migration(&outcome, true).await {
        Ok(_) => panic!("the migration must not complete in another project"),
        Err(error) => assert_eq!(error.code().as_str(), "app.migration_target_changed"),
    }
}

#[tokio::test]
async fn legacy_migration_validation_surfaces_unparseable_canvas_sources() {
    let temp = TempDir::new().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let (_project, directory) = common::create_semantic_project(&handle, &temp, "project").await;
    std::fs::write(directory.join("canvases/main/canvas.json"), b"not json").expect("invalid canvas");
    let validation = handle
        .legacy_migration_validation(&[])
        .await
        .expect("migration validation");
    assert!(
        validation
            .diagnostics()
            .iter()
            .any(
                |diagnostic| diagnostic.code() == "app.migration_source_invalid"
                    && diagnostic.path() == "canvases/main/canvas.json"
            ),
        "an unreadable canvas source must not be skipped silently: {:?}",
        validation.diagnostics()
    );
}

#[tokio::test]
async fn legacy_migration_validation_requires_confirmation_for_unreadable_sources() {
    let temp = TempDir::new().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let (_project, directory) = common::create_semantic_project(&handle, &temp, "project").await;
    let padding = "x".repeat(9 * 1024 * 1024);
    let canvas = format!(
        r#"{{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[],"edges":[],"padding":"{padding}"}}"#
    );
    std::fs::write(directory.join("canvases/main/canvas.json"), canvas).expect("oversized canvas");
    let validation = handle
        .legacy_migration_validation(&[])
        .await
        .expect("migration validation");
    assert!(
        validation.omissions().iter().any(|omission| {
            omission.code() == "app.migration_source_unreadable"
                && omission.path() == "canvases/main/canvas.json"
        }),
        "a source beyond the read limit must need confirmation: {:?}",
        validation.omissions()
    );
    assert!(
        validation
            .diagnostics()
            .iter()
            .all(|diagnostic| diagnostic.code() != "app.migration_source_unreadable"),
        "a source beyond the read limit must not block completion: {:?}",
        validation.diagnostics()
    );
}

#[tokio::test]
async fn legacy_canvas_after_long_nodes_is_offered_for_migration() {
    let temp = TempDir::new().expect("temp");
    let source = temp.path().join("legacy-long");
    std::fs::create_dir_all(source.join("canvases")).expect("canvases");
    let padding = "x".repeat(5000);
    let canvas = format!(r#"{{"nodes":[{{"id":"n1","data":"{padding}"}}],"openflowCanvas":true}}"#);
    std::fs::write(source.join("canvases/old.json"), canvas).expect("canvas");
    let (_app, handle) = common::start_app(&temp).await;
    let error = handle
        .open_project(ProjectLocation::new(source.clone()))
        .await
        .expect_err("a legacy canvas with a late marker is refused");
    assert_eq!(error.code().as_str(), "project_model.legacy_project");
    let inspection = handle
        .inspect_legacy_project(&source)
        .await
        .expect("inspect legacy")
        .expect("a migration is offered");
    assert_eq!(inspection.canvas_count(), 1);
}
