#![cfg(feature = "test-support")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, AppHandle, CancellationToken, ImageRequest, InstalledPlugin, KeyBalance,
    LogConfig, MediaInput, MediaProviderChange, MediaProviderSettings, MediaProviderSource,
    MediaRequest, MediaSelection, NewSemanticProject, PlatformPorts, PluginEnableRequest,
    PluginGeneration, PluginId, PluginInstallRequest, ProjectPatch, ProjectTransaction, SymbolId,
    TaskId, WorkspacePath,
};
use serde_json::{Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

const PROVIDER: &str = "fake-media-v12";
const PLUGIN: &str = "example.media-provider-v12";
const IMAGE_MODEL: &str = "fake-image";
const FIXTURE_KEY: &str = "offline-key";
const FIXTURE_SECRET: &str = "offline-fixture-secret";
const NODE: &str = "hero";
const LEGACY_PROVIDER: &str = "fake-media";
const LEGACY_PLUGIN: &str = "example.media-provider";
const TEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/plugins")
        .join(name)
}

async fn start_app(
    temp: &tempfile::TempDir,
    credentials: Arc<common::MemoryCredentials>,
) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::create_dir_all(&install).expect("install dir");
    let config = AppConfig::new(
        data,
        install,
        LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
    )
    .with_runtime(tokio::runtime::Handle::current())
    .with_credential_store(credentials);
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();
    (app, handle)
}

async fn install_fixture(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> InstalledPlugin {
    let path = temp.path().join(name);
    std::fs::copy(fixture_path(name), &path).expect("fixture copy");
    let inspection = handle
        .inspect_plugin_package(path, "en".to_owned(), CancellationToken::new())
        .await
        .expect("fixture inspection");
    handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
        .expect("fixture installation")
}

async fn select_provider(
    handle: &AppHandle,
    installed: &InstalledPlugin,
    provider: &str,
) -> MediaProviderSettings {
    let settings = handle.media_provider_settings().await.expect("settings");
    handle
        .apply_media_provider_settings(
            settings.revision().clone(),
            MediaProviderChange::SelectPlugin {
                provider: provider.to_owned(),
                plugin: installed.plugin().clone(),
                package_digest: installed.digest().to_hex(),
            },
        )
        .await
        .expect("select plugin source")
}

fn fixture_rules(base_url: &str) -> Map<String, Value> {
    serde_json::json!({
        "fixtureKey": FIXTURE_KEY,
        "baseUrl": base_url,
        "batch": 2,
        "watermark": false,
        "region": "global",
        "stage": "remote"
    })
    .as_object()
    .cloned()
    .expect("rule object")
}

async fn configure_provider(
    handle: &AppHandle,
    settings: Map<String, Value>,
    api_key: Option<String>,
) -> MediaProviderSettings {
    let current = handle.media_provider_settings().await.expect("settings");
    handle
        .apply_media_provider_settings(
            current.revision().clone(),
            MediaProviderChange::Configure {
                provider: PROVIDER.to_owned(),
                settings,
                api_key,
                confirm_loopback: true,
            },
        )
        .await
        .expect("configure plugin provider")
}

async fn install_and_configure(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    base_url: &str,
) -> InstalledPlugin {
    let installed = install_fixture(handle, temp, "example-media-provider-1.2.ofplugin").await;
    select_provider(handle, &installed, PROVIDER).await;
    configure_provider(
        handle,
        fixture_rules(base_url),
        Some(FIXTURE_SECRET.to_owned()),
    )
    .await;
    installed
}

async fn install_failing(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    package: &str,
) -> InstalledPlugin {
    let installed = install_fixture(handle, temp, package).await;
    select_provider(handle, &installed, PROVIDER).await;
    installed
}

async fn create_project(handle: &AppHandle, temp: &tempfile::TempDir, name: &str) -> PathBuf {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), name))
        .await
        .expect("create semantic project");
    directory
}

async fn write_image_node(handle: &AppHandle, provider: &str, model: &str, prompt: &str) {
    let epoch = handle.project_epoch().expect("epoch");
    let xml = format!(
        "<image-gen id=\"{NODE}\" name=\"{NODE}\"><params provider=\"{provider}\" model=\"{model}\" /><prompt>{prompt}</prompt></image-gen>"
    );
    let path = WorkspacePath::parse(&format!("nodes/{NODE}.xml")).expect("node path");
    let expected = handle
        .semantic_source_revision(&path)
        .expect("source revision lookup");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                xml.into_bytes(),
                expected,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write node");
}

fn image_request(provider: &str, model: &str, reference: Option<Vec<u8>>) -> MediaRequest {
    let mut request = ImageRequest::new(MediaSelection::new(provider, model), "fixture prompt");
    if let Some(bytes) = reference {
        request.images.push(MediaInput::bytes("image/png", bytes));
    }
    MediaRequest::Image(request)
}

async fn record_value(handle: &AppHandle, task: &TaskId) -> Value {
    handle
        .semantic_generation_record_for_test(task)
        .await
        .expect("record read")
        .expect("record exists")
}

fn candidate_path(record: &Value) -> String {
    record["candidates"][0]["path"]
        .as_str()
        .expect("candidate path")
        .to_owned()
}

fn candidate_hash(record: &Value) -> String {
    record["candidates"][0]["hash"]
        .as_str()
        .expect("candidate hash")
        .to_owned()
}

fn inventory_generation(handle: &AppHandle) -> PluginGeneration {
    handle.plugin_inventory().expect("inventory").generation()
}

fn rule_has_no_secret(settings: &Map<String, Value>, secret: &str) -> bool {
    settings
        .values()
        .all(|value| value.as_str() != Some(secret))
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(header, _)| header.eq_ignore_ascii_case(name))
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

#[derive(Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

struct TestServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    download_seen: Arc<Semaphore>,
    release_download: Arc<Semaphore>,
}

impl TestServer {
    async fn start(download_body: Vec<u8>, block_download: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("loopback listener");
        let address = listener.local_addr().expect("loopback address");
        let base_url = format!("http://127.0.0.1:{}", address.port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let download_seen = Arc::new(Semaphore::new(0));
        let release_download = Arc::new(Semaphore::new(0));
        let download_body = Arc::new(download_body);
        {
            let requests = Arc::clone(&requests);
            let download_seen = Arc::clone(&download_seen);
            let release_download = Arc::clone(&release_download);
            let download_body = Arc::clone(&download_body);
            let upload_url = format!("{base_url}/download");
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    let requests = Arc::clone(&requests);
                    let download_seen = Arc::clone(&download_seen);
                    let release_download = Arc::clone(&release_download);
                    let download_body = Arc::clone(&download_body);
                    let upload_url = upload_url.clone();
                    tokio::spawn(async move {
                        let Some(request) = read_request(&mut stream).await else {
                            return;
                        };
                        let path = request.path.clone();
                        requests.lock().expect("requests").push(request);
                        if path == "/download/" {
                            if block_download {
                                download_seen.add_permits(1);
                                let permit =
                                    release_download.acquire().await.expect("download release");
                                permit.forget();
                            }
                            let headers = vec![("content-type".to_owned(), "image/png".to_owned())];
                            if let Err(error) = write_response(
                                &mut stream,
                                "200 OK",
                                &headers,
                                download_body.as_slice(),
                            )
                            .await
                                && error.kind() != std::io::ErrorKind::BrokenPipe
                                && error.kind() != std::io::ErrorKind::ConnectionReset
                            {
                                eprintln!("download response failed: {error}");
                            }
                        } else if path == "/upload/" {
                            let headers =
                                vec![("x-goog-upload-url".to_owned(), upload_url.clone())];
                            write_response(&mut stream, "200 OK", &headers, &[])
                                .await
                                .expect("upload response");
                        } else {
                            write_response(&mut stream, "404 Not Found", &[], &[])
                                .await
                                .expect("not found response");
                        }
                    });
                }
            });
        }
        Self {
            base_url,
            requests,
            download_seen,
            release_download,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().expect("requests").clone()
    }

    fn upload_count(&self) -> usize {
        self.requests()
            .iter()
            .filter(|request| request.path == "/upload/")
            .count()
    }

    fn download_count(&self) -> usize {
        self.requests()
            .iter()
            .filter(|request| request.path == "/download/")
            .count()
    }

    async fn wait_for_download(&self) {
        let permit = self.download_seen.acquire().await.expect("download signal");
        permit.forget();
    }

    fn release_download(&self) {
        self.release_download.add_permits(1);
    }
}

async fn read_request(stream: &mut TcpStream) -> Option<RecordedRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
            break position + 4;
        }
        if buffer.len() > 64 * 1024 {
            return None;
        }
    };
    let head = std::str::from_utf8(&buffer[..header_end - 4]).ok()?;
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_owned();
    let path = request_line.next()?.to_owned();
    let mut headers = Vec::new();
    let mut content_length = 0_usize;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().to_owned();
        if name.eq_ignore_ascii_case("content-length") {
            content_length = value.parse().unwrap_or(0);
        }
        headers.push((name.to_owned(), value));
    }
    while buffer.len() < header_end + content_length {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    Some(RecordedRequest {
        method,
        path,
        headers,
        body: buffer[header_end..header_end + content_length].to_vec(),
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}

fn served_body(size: usize) -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    while bytes.len() < size {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        bytes.push((state >> 32) as u8);
    }
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_fixture_installs_selects_and_configures_without_exposing_the_secret() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let installed = install_fixture(&handle, &temp, "example-media-provider-1.2.ofplugin").await;
    assert_eq!(installed.plugin().as_str(), PLUGIN);
    assert_eq!(installed.version().to_string(), "1.2.0");

    let choices = handle
        .plugin_media_provider_choices()
        .await
        .expect("plugin provider choices");
    let choice = choices
        .iter()
        .find(|choice| choice.provider_id() == PROVIDER)
        .expect("fixture provider choice");
    assert_eq!(choice.plugin().as_str(), PLUGIN);
    assert_eq!(choice.plugin_name(), "Example Media Provider 1.2");
    assert_eq!(choice.version().to_string(), "1.2.0");
    assert!(choice.requires_secret());
    assert_eq!(
        choice.models().to_vec(),
        vec!["Fake image".to_owned(), "Fake video".to_owned()]
    );
    assert_eq!(choice.rules().len(), 7);
    assert!(!choice.configured());

    select_provider(&handle, &installed, PROVIDER).await;
    let applied = configure_provider(
        &handle,
        fixture_rules("http://127.0.0.1:9"),
        Some(FIXTURE_SECRET.to_owned()),
    )
    .await;
    assert_eq!(applied.providers().len(), 1);
    let entry = applied
        .providers()
        .iter()
        .find(|entry| entry.descriptor().id == PROVIDER)
        .expect("configured provider");
    assert_eq!(
        entry
            .descriptor()
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        vec![IMAGE_MODEL, "fake-video"]
    );
    assert!(entry.is_ready());
    assert!(entry.has_api_key());
    assert!(entry.missing_fields().is_empty());
    match entry.source() {
        MediaProviderSource::Plugin {
            plugin,
            name,
            version,
            digest,
        } => {
            assert_eq!(plugin.as_str(), PLUGIN);
            assert_eq!(name, "Example Media Provider 1.2");
            assert_eq!(version.to_string(), "1.2.0");
            assert_eq!(digest, &installed.digest().to_hex());
        }
        other => panic!("expected plugin source, got {other:?}"),
    }
    assert!(rule_has_no_secret(entry.settings(), FIXTURE_SECRET));
    assert!(credentials.contains_secret(FIXTURE_SECRET));
    let stored = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
        .expect("settings file");
    assert!(!stored.contains(FIXTURE_SECRET));
    assert!(stored.contains("apiKeyRef"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_quote_generates_a_staged_three_megabyte_candidate() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let mut settings = fixture_rules("http://127.0.0.1:9");
    settings.insert("stage".to_owned(), Value::String("local".to_owned()));
    let installed = install_fixture(&handle, &temp, "example-media-provider-1.2.ofplugin").await;
    select_provider(&handle, &installed, PROVIDER).await;
    configure_provider(&handle, settings, Some(FIXTURE_SECRET.to_owned())).await;
    let directory = create_project(&handle, &temp, "fixture-e2e").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");

    let quote = handle
        .plan_semantic_run(vec![node.clone()])
        .expect("plan handle")
        .result()
        .await
        .expect("semantic quote");
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node)
        .expect("node quote");
    let price = entry.quote().price().expect("fixture price");
    assert_eq!(price.price, "$0.01");
    assert_eq!(price.tips, "offline fixture");
    assert_eq!(price.total_amount, Some(0.01));

    let task = TaskId::new();
    let reference = b"fixture reference bytes".to_vec();
    let reference_length = reference.len();
    let takes = handle
        .semantic_generation_execute_media_for_test(
            node,
            task.clone(),
            image_request(PROVIDER, IMAGE_MODEL, Some(reference)),
        )
        .await
        .expect("fixture execution");
    assert_eq!(takes.len(), 1);

    let record = record_value(&handle, &task).await;
    assert_eq!(record["state"], "ready");
    assert_eq!(record["provider"]["providerId"], PROVIDER);
    assert_eq!(record["model"], IMAGE_MODEL);
    assert_eq!(
        record["checkpoint"]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        record["checkpoint"]["assets"].as_array().map(Vec::len),
        Some(0)
    );
    assert_eq!(record["checkpoint"]["stage"], "resultsavailable");
    assert_eq!(record["checkpoint"]["providerData"]["refs"], 1);
    assert_eq!(
        record["checkpoint"]["providerData"]["bytes"],
        reference_length as u64
    );
    let path = candidate_path(&record);
    let expected_hash = candidate_hash(&record);
    let candidate = std::fs::read(directory.join(&path)).expect("candidate file");
    assert_eq!(candidate.len(), 3 * 1024 * 1024);
    assert!(candidate.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
    assert_eq!(blake3::hash(&candidate).to_hex().as_str(), expected_hash);
    assert_eq!(
        record["checkpoint"]["files"][0]["hash"]
            .as_str()
            .expect("checkpoint hash"),
        expected_hash
    );
    let staging = record["checkpoint"]["files"][0]["path"]
        .as_str()
        .expect("staging path");
    assert!(staging.starts_with(".openflow/tasks/staging/"));
    assert!(!directory.join(staging).exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deferred_generate_retries_within_the_readiness_budget() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let mut settings = fixture_rules("http://127.0.0.1:9");
    settings.insert("stage".to_owned(), Value::String("local".to_owned()));
    settings.insert("deferOnce".to_owned(), Value::Bool(true));
    let installed = install_fixture(&handle, &temp, "example-media-provider-1.2.ofplugin").await;
    select_provider(&handle, &installed, PROVIDER).await;
    configure_provider(&handle, settings, Some(FIXTURE_SECRET.to_owned())).await;
    create_project(&handle, &temp, "fixture-deferred").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let task = TaskId::new();

    let takes = handle
        .semantic_generation_execute_media_for_test(
            node,
            task.clone(),
            image_request(PROVIDER, IMAGE_MODEL, None),
        )
        .await
        .expect("deferred generate is retried");
    assert_eq!(takes.len(), 1);
    let record = record_value(&handle, &task).await;
    assert_eq!(record["state"], "ready");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_candidate_delivery_recovers_from_the_result_checkpoint() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let server = TestServer::start(served_body(3 * 1024 * 1024), false).await;
    install_and_configure(&handle, &temp, &server.base_url).await;
    let directory = create_project(&handle, &temp, "fixture-recovery").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let task = TaskId::new();
    let blocker = directory.join(format!(
        ".openflow/tasks/candidates/{NODE}-{}-0.png",
        task.as_str()
    ));
    std::fs::create_dir_all(&blocker).expect("candidate blocker");

    let error = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            task.clone(),
            image_request(PROVIDER, IMAGE_MODEL, None),
        )
        .await
        .expect_err("candidate delivery fails");
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    let failed = record_value(&handle, &task).await;
    assert_eq!(failed["state"], "resultUnknown");
    assert_eq!(
        failed["checkpoint"]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(failed["candidates"].as_array().map(Vec::len), Some(0));
    assert_eq!(server.download_count(), 1);
    let staging = failed["checkpoint"]["files"][0]["path"]
        .as_str()
        .expect("staging path")
        .to_owned();
    assert!(directory.join(&staging).is_file());

    std::fs::remove_dir_all(&blocker).expect("remove candidate blocker");
    let takes = handle
        .resume_semantic_generation(task.clone())
        .expect("resume handle")
        .result()
        .await
        .expect("recovered from checkpoint files");
    assert_eq!(takes.len(), 1);
    assert_eq!(server.download_count(), 1);
    let recovered = record_value(&handle, &task).await;
    assert_eq!(recovered["state"], "ready");
    assert_eq!(
        recovered["checkpoint"]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        recovered["checkpoint"]["assets"].as_array().map(Vec::len),
        Some(0)
    );
    let candidate = directory.join(candidate_path(&recovered));
    assert!(candidate.is_file());
    let bytes = std::fs::read(&candidate).expect("candidate bytes");
    assert_eq!(
        blake3::hash(&bytes).to_hex().as_str(),
        candidate_hash(&recovered)
    );
    assert!(!directory.join(&staging).exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabling_the_plugin_mid_resume_keeps_the_result_unknown() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let server = TestServer::start(served_body(3 * 1024 * 1024), true).await;
    install_and_configure(&handle, &temp, &server.base_url).await;
    create_project(&handle, &temp, "fixture-ambiguous").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let task = TaskId::new();

    let execute = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(
                    node,
                    task,
                    image_request(PROVIDER, IMAGE_MODEL, Some(b"reference".to_vec())),
                )
                .await
        }
    });
    tokio::time::timeout(TEST_TIMEOUT, server.wait_for_download())
        .await
        .expect("download signal");
    let accepted = record_value(&handle, &task).await;
    assert_eq!(accepted["checkpoint"]["stage"], "accepted");
    assert_eq!(accepted["checkpoint"]["providerData"]["remoteId"], "task-1");

    let plugin = PluginId::parse(PLUGIN).expect("plugin id");
    handle
        .set_plugin_enabled(PluginEnableRequest::new(
            plugin,
            inventory_generation(&handle),
            false,
        ))
        .await
        .expect("disable plugin");
    server.release_download();
    let error = tokio::time::timeout(TEST_TIMEOUT, execute)
        .await
        .expect("execute timed out")
        .expect("join")
        .expect_err("resume is ambiguous");
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    let after = record_value(&handle, &task).await;
    assert_eq!(after["state"], "resultUnknown");
    assert_eq!(after["checkpoint"]["providerData"]["remoteId"], "task-1");
    assert_eq!(server.upload_count(), 1);

    let refused = handle
        .semantic_generation_execute_media_for_test(
            node,
            TaskId::new(),
            image_request(PROVIDER, IMAGE_MODEL, None),
        )
        .await
        .expect_err("disabled provider is unavailable");
    assert!(!refused.code().as_str().is_empty());
    assert_eq!(server.upload_count(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_http_upload_carries_exact_reference_bytes_and_downloads_the_staged_result() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let download = served_body(3 * 1024 * 1024);
    let server = TestServer::start(download.clone(), false).await;
    install_and_configure(&handle, &temp, &server.base_url).await;
    let directory = create_project(&handle, &temp, "fixture-http").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let task = TaskId::new();
    let reference = b"raw reference body".to_vec();

    let takes = handle
        .semantic_generation_execute_media_for_test(
            node,
            task.clone(),
            image_request(PROVIDER, IMAGE_MODEL, Some(reference.clone())),
        )
        .await
        .expect("fixture http execution");
    assert_eq!(takes.len(), 1);
    let requests = server.requests();
    let upload = requests
        .iter()
        .find(|request| request.path == "/upload/")
        .expect("upload request");
    assert_eq!(upload.method, "POST");
    assert_eq!(upload.body, reference);
    assert_eq!(
        header_value(&upload.headers, "x-fixture-key"),
        Some(FIXTURE_KEY)
    );
    assert_eq!(
        header_value(&upload.headers, "authorization"),
        Some("Bearer offline-fixture-secret")
    );
    let download_request = requests
        .iter()
        .find(|request| request.path == "/download/")
        .expect("download request");
    assert_eq!(download_request.method, "GET");
    assert_eq!(
        header_value(&download_request.headers, "authorization"),
        Some("Bearer offline-fixture-secret")
    );

    let record = record_value(&handle, &task).await;
    assert_eq!(record["state"], "ready");
    assert_eq!(
        record["checkpoint"]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        record["checkpoint"]["assets"].as_array().map(Vec::len),
        Some(0)
    );
    let candidate = directory.join(candidate_path(&record));
    let bytes = std::fs::read(&candidate).expect("candidate bytes");
    assert_eq!(bytes, download);
    assert_eq!(
        blake3::hash(&bytes).to_hex().as_str(),
        candidate_hash(&record)
    );
    let staging = record["checkpoint"]["files"][0]["path"]
        .as_str()
        .expect("staging path");
    assert!(!directory.join(staging).exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_media_provider_compatibility_uses_the_same_adapter() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    let installed = install_fixture(&handle, &temp, "example-media-provider.ofplugin").await;
    assert_eq!(installed.plugin().as_str(), LEGACY_PLUGIN);
    let choices = handle
        .plugin_media_provider_choices()
        .await
        .expect("plugin provider choices");
    let choice = choices
        .iter()
        .find(|choice| choice.provider_id() == LEGACY_PROVIDER)
        .expect("legacy provider choice");
    assert!(!choice.requires_secret());
    let applied = select_provider(&handle, &installed, LEGACY_PROVIDER).await;
    let entry = applied
        .providers()
        .iter()
        .find(|entry| entry.descriptor().id == LEGACY_PROVIDER)
        .expect("legacy provider");
    assert!(entry.is_ready());
    match entry.source() {
        MediaProviderSource::Plugin { .. } => {}
        other => panic!("expected plugin source, got {other:?}"),
    }

    create_project(&handle, &temp, "legacy-e2e").await;
    write_image_node(&handle, LEGACY_PROVIDER, "fake-image", "legacy prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let quote = handle
        .plan_semantic_run(vec![node.clone()])
        .expect("plan handle")
        .result()
        .await
        .expect("semantic quote");
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node)
        .expect("node quote");
    let price = entry.quote().price().expect("legacy price");
    assert_eq!(price.total_amount, Some(1.0));
    assert!(price.price.contains("USD"));

    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(
            node,
            task.clone(),
            image_request(LEGACY_PROVIDER, "fake-image", None),
        )
        .await
        .expect("legacy execution");
    assert_eq!(takes.len(), 1);
    let record = record_value(&handle, &task).await;
    assert_eq!(record["state"], "ready");
    assert_eq!(candidate_hash(&record).len(), 64);

    let balance = handle
        .media_balance(LEGACY_PROVIDER, true)
        .expect("balance handle")
        .result()
        .await
        .expect("legacy balance");
    let balance = balance.balance();
    assert_eq!(balance.balance, 10.0);
    assert_eq!(balance.unit, "USD");
    assert_eq!(balance.key_balance, KeyBalance::Unlimited);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_catalog_and_unknown_staging_leave_stable_failures() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    install_failing(
        &handle,
        &temp,
        "example-media-provider-1.2-malformed.ofplugin",
    )
    .await;
    let current = handle.media_provider_settings().await.expect("settings");
    let error = match handle
        .apply_media_provider_settings(
            current.revision().clone(),
            MediaProviderChange::Configure {
                provider: PROVIDER.to_owned(),
                settings: fixture_rules(""),
                api_key: Some(FIXTURE_SECRET.to_owned()),
                confirm_loopback: false,
            },
        )
        .await
    {
        Ok(_) => panic!("invalid provider catalog was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "providers.invalid_config");
    let settings = handle.media_provider_settings().await.expect("settings");
    assert_eq!(settings.providers().len(), 1);
    let entry = settings
        .providers()
        .iter()
        .find(|entry| entry.descriptor().id == PROVIDER)
        .expect("malformed provider entry");
    assert!(!entry.is_ready());
    match entry.source() {
        MediaProviderSource::Unavailable { reason } => {
            assert_eq!(reason.code().as_str(), "providers.invalid_config");
        }
        other => panic!("expected unavailable source, got {other:?}"),
    }
    let stored = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
        .expect("settings file");
    assert!(!stored.contains("\"region\""));
    assert!(!stored.contains(FIXTURE_SECRET));
    assert!(!credentials.contains_secret(FIXTURE_SECRET));
    app.shutdown().await.expect("shutdown");

    let temp = tempfile::tempdir().expect("temp");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = start_app(&temp, Arc::clone(&credentials)).await;
    install_and_configure_package(
        &handle,
        &temp,
        "example-media-provider-1.2-unknown-staging.ofplugin",
    )
    .await;
    create_project(&handle, &temp, "fixture-token").await;
    write_image_node(&handle, PROVIDER, IMAGE_MODEL, "fixture prompt").await;
    let node = SymbolId::parse(NODE).expect("node");
    let task = TaskId::new();
    let error = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            task.clone(),
            image_request(PROVIDER, IMAGE_MODEL, None),
        )
        .await
        .expect_err("unknown staging token");
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    let record = record_value(&handle, &task).await;
    assert_eq!(record["state"], "resultUnknown");
    assert_eq!(record["checkpoint"]["providerData"]["remoteId"], "task-1");
    assert_eq!(record["candidates"].as_array().map(Vec::len), Some(0));
    let resubmitted = handle
        .semantic_generation_execute_media_for_test(
            node,
            task,
            image_request(PROVIDER, IMAGE_MODEL, None),
        )
        .await
        .expect_err("accepted task is never resubmitted");
    assert_eq!(resubmitted.code().as_str(), "providers.result_unknown");
    app.shutdown().await.expect("shutdown");
}

async fn install_and_configure_package(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    package: &str,
) {
    let installed = install_fixture(handle, temp, package).await;
    select_provider(handle, &installed, PROVIDER).await;
    configure_provider(
        handle,
        fixture_rules("http://127.0.0.1:9"),
        Some(FIXTURE_SECRET.to_owned()),
    )
    .await;
}
