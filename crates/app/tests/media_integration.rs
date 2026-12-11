mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use app::{
    App, AppConfig, GenerationRequest, LogConfig, MediaRequest, PlatformPorts, ProjectLocation,
    TaskId, TaskState,
};
use providers::{ImageRequest, MediaSelection, MediaSource, MediaType, VideoRequest};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify};

const VOLC_IMAGE_MODEL: &str = "doubao-seedream-5-5-261028";
const VOLC_VIDEO_MODEL: &str = "doubao-seedance-2-5-260628";

fn minimal_png(marker: u8) -> Vec<u8> {
    let mut bytes = vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222,
    ];
    bytes.push(marker);
    bytes
}

fn minimal_mp4(marker: u8) -> Vec<u8> {
    let mut bytes = vec![
        0, 0, 0, 20, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 2, 0, b'm', b'p', b'4',
        b'1',
    ];
    bytes.push(marker);
    bytes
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
        for (word, bytes) in words.iter_mut().take(16).zip(chunk.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes);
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
    let mut output = String::with_capacity(64);
    for word in state {
        for byte in word.to_be_bytes() {
            output.push_str(&format!("{byte:02x}"));
        }
    }
    output
}

struct FakeServerState {
    submit_count: AtomicUsize,
    poll_count: AtomicUsize,
    asset0_downloads: AtomicUsize,
    asset1_downloads: AtomicUsize,
    submit_returns_500: AtomicBool,
    poll_mode: Mutex<PollBehavior>,
    poll_gate: Arc<Notify>,
    poll_entered: Arc<Notify>,
    on_submit_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    remote_id: String,
    video_bytes: Vec<u8>,
    image0_bytes: Vec<u8>,
    image1_bytes: Vec<u8>,
}

#[derive(Clone, Copy)]
enum PollBehavior {
    ImmediateSuccess,
    PendingThenGate,
    AlwaysPending,
}

impl FakeServerState {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            submit_count: AtomicUsize::new(0),
            poll_count: AtomicUsize::new(0),
            asset0_downloads: AtomicUsize::new(0),
            asset1_downloads: AtomicUsize::new(0),
            submit_returns_500: AtomicBool::new(false),
            poll_mode: Mutex::new(PollBehavior::ImmediateSuccess),
            poll_gate: Arc::new(Notify::new()),
            poll_entered: Arc::new(Notify::new()),
            on_submit_hook: Mutex::new(None),
            remote_id: "remote-task-001".to_owned(),
            video_bytes: minimal_mp4(7),
            image0_bytes: minimal_png(1),
            image1_bytes: minimal_png(2),
        })
    }
}

async fn spawn_fake_provider_server(
    state: Arc<FakeServerState>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake provider");
    let address = listener.local_addr().expect("local addr");
    let base_url = format!("http://127.0.0.1:{}", address.port());
    let server_base = base_url.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let state = Arc::clone(&state);
            let server_base = server_base.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let Ok(read_bytes) = socket.read(&mut buffer).await else {
                    return;
                };
                if read_bytes == 0 {
                    return;
                }
                let request_text = String::from_utf8_lossy(&buffer[..read_bytes]);
                let first_line = request_text.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");

                let (status, content_type, body): (&str, &str, Vec<u8>) = match (method, path) {
                    ("POST", "/api/v3/contents/generations/tasks") => {
                        state.submit_count.fetch_add(1, Ordering::SeqCst);
                        if let Some(hook) = state.on_submit_hook.lock().await.as_ref() {
                            hook();
                        }
                        if state.submit_returns_500.load(Ordering::SeqCst) {
                            (
                                "500 Internal Server Error",
                                "application/json",
                                json!({ "error": { "message": "upstream failure" } })
                                    .to_string()
                                    .into_bytes(),
                            )
                        } else {
                            (
                                "200 OK",
                                "application/json",
                                json!({ "id": state.remote_id }).to_string().into_bytes(),
                            )
                        }
                    }
                    ("GET", path) if path.starts_with("/api/v3/contents/generations/tasks/") => {
                        state.poll_count.fetch_add(1, Ordering::SeqCst);
                        let behavior = *state.poll_mode.lock().await;
                        match behavior {
                            PollBehavior::ImmediateSuccess => (
                                "200 OK",
                                "application/json",
                                json!({
                                    "status": "succeeded",
                                    "content": {
                                        "video_url": format!("{server_base}/assets/video.mp4")
                                    }
                                })
                                .to_string()
                                .into_bytes(),
                            ),
                            PollBehavior::PendingThenGate => {
                                state.poll_entered.notify_waiters();
                                state.poll_gate.notified().await;
                                (
                                    "200 OK",
                                    "application/json",
                                    json!({
                                        "status": "succeeded",
                                        "content": {
                                            "video_url": format!("{server_base}/assets/video.mp4")
                                        }
                                    })
                                    .to_string()
                                    .into_bytes(),
                                )
                            }
                            PollBehavior::AlwaysPending => {
                                state.poll_entered.notify_waiters();
                                (
                                    "200 OK",
                                    "application/json",
                                    json!({ "status": "running" }).to_string().into_bytes(),
                                )
                            }
                        }
                    }
                    ("POST", "/api/v3/images/generations") => {
                        state.submit_count.fetch_add(1, Ordering::SeqCst);
                        if state.submit_returns_500.load(Ordering::SeqCst) {
                            (
                                "500 Internal Server Error",
                                "application/json",
                                json!({ "error": { "message": "upstream failure" } })
                                    .to_string()
                                    .into_bytes(),
                            )
                        } else {
                            (
                                "200 OK",
                                "application/json",
                                json!({
                                    "data": [
                                        { "url": format!("{server_base}/assets/image-0.png") }
                                    ]
                                })
                                .to_string()
                                .into_bytes(),
                            )
                        }
                    }
                    ("POST", "/template/images") => {
                        state.submit_count.fetch_add(1, Ordering::SeqCst);
                        (
                            "200 OK",
                            "application/json",
                            json!({
                                "images": [
                                    { "url": format!("{server_base}/assets/image-0.png"), "mime": "image/png" },
                                    { "url": format!("{server_base}/assets/image-1.png"), "mime": "image/png" }
                                ]
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    }
                    ("GET", "/assets/video.mp4") => {
                        state.asset0_downloads.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", "video/mp4", state.video_bytes.clone())
                    }
                    ("GET", "/assets/image-0.png") => {
                        state.asset0_downloads.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", "image/png", state.image0_bytes.clone())
                    }
                    ("GET", "/assets/image-1.png") => {
                        state.asset1_downloads.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", "image/png", state.image1_bytes.clone())
                    }
                    _ => (
                        "404 Not Found",
                        "application/json",
                        json!({ "error": "not found" }).to_string().into_bytes(),
                    ),
                };
                let response_head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                if socket.write_all(response_head.as_bytes()).await.is_ok()
                    && socket.write_all(&body).await.is_ok()
                {
                    drop(socket.shutdown().await);
                }
            });
        }
    });
    (base_url, handle)
}

fn write_settings(data_dir: &Path, settings: &Value) {
    fs::create_dir_all(data_dir).expect("create data dir");
    fs::write(
        data_dir.join("settings.json"),
        serde_json::to_vec_pretty(settings).expect("encode settings"),
    )
    .expect("write settings");
}

fn volcengine_settings(base_url: &str, api_key: &str, theme: &str) -> Value {
    json!({
        "settings": {
            "ui": {
                "theme": theme
            },
            "mediaProviders": {
                "volcengine": {
                    "apiKey": api_key,
                    "baseUrl": format!("{base_url}/api/v3/"),
                    "imageModel": VOLC_IMAGE_MODEL,
                    "videoModel": VOLC_VIDEO_MODEL
                }
            }
        }
    })
}

fn template_provider_settings(base_url: &str, api_key: &str) -> Value {
    json!({
        "settings": {
            "mediaProviders": {
                "dual-template": {
                    "apiKey": api_key,
                    "baseUrl": format!("{base_url}/"),
                    "template": {
                        "version": 1,
                        "id": "dual-template",
                        "label": "Dual Template",
                        "baseUrl": format!("{base_url}/"),
                        "authentication": { "type": "bearer" },
                        "models": [
                            { "id": "dual-img-1", "label": "Dual Image", "type": "image" }
                        ],
                        "operations": {
                            "image": {
                                "generate": {
                                    "request": {
                                        "method": "POST",
                                        "path": "template/images",
                                        "json": {
                                            "prompt": { "from": "/prompt" }
                                        }
                                    },
                                    "response": {
                                        "type": "sync",
                                        "assets": "/images",
                                        "assetUrl": "/url",
                                        "assetMimeType": "/mime"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

async fn start_app_with_project(
    data_dir: PathBuf,
    install_dir: PathBuf,
    logs_dir: PathBuf,
    project_dir: PathBuf,
) -> (App, app::AppHandle) {
    fs::create_dir_all(&data_dir).expect("data dir");
    fs::create_dir_all(&install_dir).expect("install dir");
    fs::create_dir_all(&project_dir).expect("project dir");
    let config = AppConfig::new(data_dir, install_dir, LogConfig::new(logs_dir, "0.1.0"))
        .with_runtime(tokio::runtime::Handle::current())
        .with_credential_store(Arc::new(common::MemoryCredentials::default()))
        .with_media_loopback_downloads_for_tests();
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();
    handle
        .open_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    (app, handle)
}

#[tokio::test]
async fn legacy_v1_task_recovers_and_preserves_original_v1_file() {
    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    let install_dir = temp.path().join("install");
    let project_dir = temp.path().join("project");
    fs::create_dir_all(project_dir.join("assets")).expect("assets dir");

    let artifact_bytes = minimal_png(42);
    let artifact_hash = sha256_hex(&artifact_bytes);
    fs::write(project_dir.join("assets/legacy-image.png"), &artifact_bytes)
        .expect("write legacy artifact");

    let blob_text = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
    let blob_hash = sha256_hex(blob_text.as_bytes());

    let canonical_project = fs::canonicalize(&project_dir).expect("canonical project");
    let cwd_string = canonical_project.to_string_lossy().into_owned();
    let workspace_hash = sha256_hex(cwd_string.as_bytes());
    let legacy_dir = data_dir
        .join("mediaTasks")
        .join(format!("workspace{workspace_hash}"));
    fs::create_dir_all(&legacy_dir).expect("legacy dir");
    fs::write(
        legacy_dir.join(format!("media{blob_hash}.bin")),
        blob_text.as_bytes(),
    )
    .expect("write legacy blob");

    let fixture_template = include_str!("fixtures/legacy-media-task.json");
    let mut fixture_json: Value = serde_json::from_str(fixture_template).expect("parse fixture");
    fixture_json["cwd"] = Value::String(cwd_string);
    fixture_json["checkpoint"]["files"][0]["hash"] = Value::String(artifact_hash);
    fixture_json["blobs"][0]["hash"] = Value::String(blob_hash);
    fixture_json["blobs"][0]["size"] = Value::from(blob_text.len() as u64);
    let legacy_bytes = serde_json::to_vec_pretty(&fixture_json).expect("encode legacy");
    let legacy_file = legacy_dir.join("task550e8400e29b41d4a716446655440000.json");
    fs::write(&legacy_file, &legacy_bytes).expect("write legacy file");

    let (mut app, handle) = start_app_with_project(
        data_dir.clone(),
        install_dir,
        temp.path().join("logs"),
        project_dir,
    )
    .await;

    let task_id = TaskId::parse("550e8400-e29b-41d4-a716-446655440000").expect("task id");
    let resumed = handle
        .resume_generation(&task_id)
        .expect("resume legacy task")
        .result()
        .await
        .expect("legacy resume succeeded offline");
    assert_eq!(resumed.media().len(), 1);
    assert_eq!(resumed.media()[0].kind, MediaType::Image);
    assert_eq!(
        resumed.media()[0].source,
        MediaSource::Bytes(artifact_bytes)
    );

    let after_legacy_bytes = fs::read(&legacy_file).expect("read legacy file after resume");
    assert_eq!(after_legacy_bytes, legacy_bytes);

    let v2_file = data_dir.join("mediaTasks/v2/550e8400-e29b-41d4-a716-446655440000.json");
    assert!(v2_file.exists());

    fs::write(&v2_file, b"{corrupt json").expect("corrupt v2 file");
    let corrupt_err = handle
        .resume_generation(&task_id)
        .expect("start resume with corrupt v2")
        .result()
        .await
        .expect_err("corrupt v2 must not fall back to v1");
    assert_eq!(corrupt_err.code().as_str(), "app.worker_failed");
    assert_eq!(fs::read(&v2_file).expect("v2 preserved"), b"{corrupt json");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn concurrent_resume_deduplicates_and_project_switch_cancels() {
    let server_state = FakeServerState::new();
    *server_state.poll_mode.lock().await = PollBehavior::PendingThenGate;
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    let install_dir = temp.path().join("install");
    let project_a = temp.path().join("project-a");
    let project_b = temp.path().join("project-b");
    fs::create_dir_all(&project_b).expect("project b");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-1", "dark"),
    );

    let (mut app, handle) =
        start_app_with_project(data_dir, install_dir, temp.path().join("logs"), project_a).await;

    let video_request = GenerationRequest::new(MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "waves at sunset",
    )));
    let task_handle = handle.generate(video_request).expect("start video");
    let task_id = task_handle.id().clone();

    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("poll entered");
    task_handle.cancel();
    let initial_err = task_handle
        .result()
        .await
        .expect_err("cancelled after accept yields result unknown");
    assert_eq!(initial_err.code().as_str(), "providers.result_unknown");
    assert!(matches!(
        handle.task(&task_id).expect("snapshot").state(),
        TaskState::ResultUnknown(_)
    ));
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    server_state.poll_count.store(0, Ordering::SeqCst);
    let resume_one = handle.resume_generation(&task_id).expect("resume 1");
    let resume_two = handle.resume_generation(&task_id).expect("resume 2");

    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("dedup poll entered");
    server_state.poll_gate.notify_waiters();

    let (result_one, result_two) = tokio::join!(resume_one.result(), resume_two.result());
    let output_one = result_one.expect("resume 1 succeeded");
    let output_two = result_two.expect("resume 2 succeeded");
    assert_eq!(output_one.media().len(), 1);
    assert_eq!(output_two.media().len(), 1);
    assert_eq!(server_state.poll_count.load(Ordering::SeqCst), 1);
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    *server_state.poll_mode.lock().await = PollBehavior::AlwaysPending;
    let second_request = GenerationRequest::new(MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "clouds drifting",
    )));
    let running_handle = handle.generate(second_request).expect("start second video");
    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("second video polling");

    handle
        .open_project(ProjectLocation::new(project_b))
        .await
        .expect("switch to project b");
    let switched_err = running_handle
        .result()
        .await
        .expect_err("project switch cancels in-flight wait");
    assert!(
        switched_err.code().as_str() == "providers.result_unknown"
            || switched_err.code().as_str() == "providers.cancelled"
            || switched_err.code().as_str() == "app.cancelled"
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn server_500_after_submit_preserves_result_unknown_without_duplicate_submit() {
    let server_state = FakeServerState::new();
    server_state
        .submit_returns_500
        .store(true, Ordering::SeqCst);
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-500", "dark"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir,
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("volcengine", VOLC_IMAGE_MODEL),
        "a red lantern",
    )));
    let task_handle = handle.generate(request).expect("start image");
    let task_id = task_handle.id().clone();
    let error = task_handle
        .result()
        .await
        .expect_err("500 after submit must be result unknown");
    assert_eq!(error.code().as_str(), "providers.server_error");
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    let snapshot = handle.task(&task_id).expect("task snapshot");
    assert!(matches!(snapshot.state(), TaskState::ResultUnknown(_)));

    let missing_resume = handle
        .resume_generation(&task_id)
        .expect("resume without remote id")
        .result()
        .await
        .expect_err("no remote id cannot resume");
    assert_eq!(missing_resume.code().as_str(), "app.task_not_resumable");
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    app.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
#[tokio::test]
async fn checkpoint_write_failure_keeps_in_memory_remote_id_for_same_process_resume() {
    use std::os::unix::fs::PermissionsExt;

    let server_state = FakeServerState::new();
    *server_state.poll_mode.lock().await = PollBehavior::AlwaysPending;
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    let v2_dir = data_dir.join("mediaTasks/v2");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-ro", "dark"),
    );

    let v2_dir_for_hook = v2_dir.clone();
    *server_state.on_submit_hook.lock().await = Some(Box::new(move || {
        if v2_dir_for_hook.exists() {
            fs::set_permissions(&v2_dir_for_hook, fs::Permissions::from_mode(0o500))
                .expect("set v2 dir read-only");
        }
    }));

    let (mut app, handle) = start_app_with_project(
        data_dir.clone(),
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "rain on glass",
    )));
    let task_handle = handle.generate(request).expect("start video");
    let task_id = task_handle.id().clone();

    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("polling started despite checkpoint write failure");
    task_handle.cancel();
    let first_err = task_handle
        .result()
        .await
        .expect_err("cancelled after accept");
    assert_eq!(first_err.code().as_str(), "providers.result_unknown");
    assert!(matches!(
        handle.task(&task_id).expect("snapshot").state(),
        TaskState::ResultUnknown(_)
    ));
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    let v2_record_path = v2_dir.join(format!("{}.json", task_id.as_str().to_ascii_lowercase()));
    let stored_text = fs::read_to_string(&v2_record_path).expect("read v2 record");
    assert!(
        !stored_text.contains("remote-task-001"),
        "disk checkpoint should not contain remote id when directory was read-only"
    );

    fs::set_permissions(&v2_dir, fs::Permissions::from_mode(0o700)).expect("restore permissions");
    *server_state.poll_mode.lock().await = PollBehavior::ImmediateSuccess;

    let resumed = handle
        .resume_generation(&task_id)
        .expect("resume using in-memory remote id")
        .result()
        .await
        .expect("resume succeeded via in-memory remote id");
    assert_eq!(resumed.media().len(), 1);
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn complete_local_artifacts_recover_offline_with_zero_remote_calls() {
    let server_state = FakeServerState::new();
    let (base_url, server_handle) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-offline", "dark"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir,
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("volcengine", VOLC_IMAGE_MODEL),
        "forest mist",
    )));
    let task_handle = handle.generate(request).expect("generate image");
    let task_id = task_handle.id().clone();
    let output = task_handle.result().await.expect("image succeeded");
    assert_eq!(output.media().len(), 1);
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 1);
    assert_eq!(server_state.asset0_downloads.load(Ordering::SeqCst), 1);

    server_handle.abort();
    server_state.submit_count.store(0, Ordering::SeqCst);
    server_state.poll_count.store(0, Ordering::SeqCst);
    server_state.asset0_downloads.store(0, Ordering::SeqCst);

    let offline = handle
        .resume_generation(&task_id)
        .expect("resume offline")
        .result()
        .await
        .expect("complete local artifacts recover offline");
    assert_eq!(offline.media().len(), 1);
    assert_eq!(
        offline.media()[0].source,
        MediaSource::Bytes(server_state.image0_bytes.clone())
    );
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 0);
    assert_eq!(server_state.poll_count.load(Ordering::SeqCst), 0);
    assert_eq!(server_state.asset0_downloads.load(Ordering::SeqCst), 0);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_parameter_shape_generates_against_the_builtin_schema() {
    let server_state = FakeServerState::new();
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-legacy", "dark"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir,
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let mut image = ImageRequest::new(
        MediaSelection::new("volcengine", VOLC_IMAGE_MODEL),
        "a red lantern",
    );
    image.n = Some(1);
    image.ratio = Some("16:9".to_owned());
    image.size = Some("2K".to_owned());
    let output = handle
        .generate(GenerationRequest::new(MediaRequest::Image(image)))
        .expect("start image")
        .result()
        .await
        .expect("image succeeded");
    assert_eq!(output.media().len(), 1);

    let mut video = VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "waves at sunset",
    );
    video.duration = Some(5.0);
    video.ratio = Some("16:9".to_owned());
    video.resolution = Some("720p".to_owned());
    video.generate_audio = Some(true);
    video.watermark = Some(false);
    let output = handle
        .generate(GenerationRequest::new(MediaRequest::Video(video)))
        .expect("start video")
        .result()
        .await
        .expect("video succeeded");
    assert_eq!(output.media().len(), 1);
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 2);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn partial_local_artifacts_pass_verified_indices_to_resume() {
    let server_state = FakeServerState::new();
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    let project_dir = temp.path().join("project");
    write_settings(
        &data_dir,
        &template_provider_settings(&base_url, "template-secret"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir.clone(),
        temp.path().join("install"),
        temp.path().join("logs"),
        project_dir.clone(),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("dual-template", "dual-img-1"),
        "two geometric shapes",
    )));
    let task_handle = handle.generate(request).expect("generate dual");
    let task_id = task_handle.id().clone();
    let output = task_handle.result().await.expect("dual succeeded");
    assert_eq!(output.media().len(), 2);
    assert_eq!(server_state.asset0_downloads.load(Ordering::SeqCst), 1);
    assert_eq!(server_state.asset1_downloads.load(Ordering::SeqCst), 1);

    let v2_path = data_dir
        .join("mediaTasks/v2")
        .join(format!("{}.json", task_id.as_str().to_ascii_lowercase()));
    let record: Value =
        serde_json::from_slice(&fs::read(&v2_path).expect("read v2")).expect("parse v2");
    let second_relative = record["artifacts"][1]["relativePath"]
        .as_str()
        .expect("second artifact path");
    fs::remove_file(project_dir.join(second_relative)).expect("delete second artifact");

    server_state.submit_count.store(0, Ordering::SeqCst);
    server_state.asset0_downloads.store(0, Ordering::SeqCst);
    server_state.asset1_downloads.store(0, Ordering::SeqCst);

    let resumed = handle
        .resume_generation(&task_id)
        .expect("resume partial")
        .result()
        .await
        .expect("partial resume succeeded");
    assert_eq!(resumed.media().len(), 2);
    assert_eq!(resumed.media()[0].index, 0);
    assert_eq!(resumed.media()[1].index, 1);
    assert_eq!(server_state.submit_count.load(Ordering::SeqCst), 0);
    assert_eq!(server_state.asset0_downloads.load(Ordering::SeqCst), 0);
    assert_eq!(server_state.asset1_downloads.load(Ordering::SeqCst), 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn connection_change_refuses_remote_query_while_unrelated_setting_still_resumes() {
    let server_state = FakeServerState::new();
    *server_state.poll_mode.lock().await = PollBehavior::AlwaysPending;
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "original-api-key", "dark"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir.clone(),
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "starry night sky",
    )));
    let task_handle = handle.generate(request).expect("start video");
    let task_id = task_handle.id().clone();
    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("poll entered");
    task_handle.cancel();
    let cancelled_err = task_handle
        .result()
        .await
        .expect_err("cancelled after accept");
    assert_eq!(cancelled_err.code().as_str(), "providers.result_unknown");

    server_state.poll_count.store(0, Ordering::SeqCst);
    *server_state.poll_mode.lock().await = PollBehavior::ImmediateSuccess;

    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "rotated-api-key", "dark"),
    );
    let mismatch_err = handle
        .resume_generation(&task_id)
        .expect("resume with changed api key")
        .result()
        .await
        .expect_err("changed connection must refuse remote query");
    assert_eq!(mismatch_err.code().as_str(), "providers.result_unknown");
    assert_eq!(server_state.poll_count.load(Ordering::SeqCst), 0);

    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "original-api-key", "light"),
    );
    let resumed = handle
        .resume_generation(&task_id)
        .expect("resume with unrelated theme change")
        .result()
        .await
        .expect("unrelated setting change must still resume");
    assert_eq!(resumed.media().len(), 1);
    assert_eq!(server_state.poll_count.load(Ordering::SeqCst), 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn close_project_drains_in_flight_checkpoint_and_persists_result_unknown() {
    let server_state = FakeServerState::new();
    *server_state.poll_mode.lock().await = PollBehavior::AlwaysPending;
    let (base_url, _server) = spawn_fake_provider_server(Arc::clone(&server_state)).await;

    let temp = tempfile::tempdir().expect("temp");
    let data_dir = temp.path().join("data");
    write_settings(
        &data_dir,
        &volcengine_settings(&base_url, "secret-key-close-drain", "dark"),
    );

    let (mut app, handle) = start_app_with_project(
        data_dir.clone(),
        temp.path().join("install"),
        temp.path().join("logs"),
        temp.path().join("project"),
    )
    .await;

    let request = GenerationRequest::new(MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("volcengine", VOLC_VIDEO_MODEL),
        "lighthouse in storm",
    )));
    let task_handle = handle.generate(request).expect("start video");
    let task_id = task_handle.id().clone();

    tokio::time::timeout(Duration::from_secs(5), server_state.poll_entered.notified())
        .await
        .expect("poll entered");

    handle.close_project().await.expect("close project");

    let v2_path = data_dir
        .join("mediaTasks/v2")
        .join(format!("{}.json", task_id.as_str().to_ascii_lowercase()));
    let stored: Value =
        serde_json::from_slice(&fs::read(&v2_path).expect("read v2 record after close"))
            .expect("parse v2 record");
    assert_eq!(stored["state"], Value::String("resultUnknown".to_owned()));
    assert_eq!(
        stored["checkpoint"]["providerData"]["remoteId"],
        Value::String("remote-task-001".to_owned())
    );
    assert!(stored["terminalAtUs"].is_i64());

    let err = task_handle
        .result()
        .await
        .expect_err("close project must end in-flight generation with result unknown");
    assert!(
        err.code().as_str() == "providers.result_unknown"
            || err.code().as_str() == "providers.cancelled"
    );

    app.shutdown().await.expect("shutdown");
}
