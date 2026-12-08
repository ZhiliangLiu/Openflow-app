use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

use app::App;
use app::AppConfig;
use app::AppHandle;
use app::CanvasCommand;
use app::CanvasDocument;
use app::NodeId;
use app::PlatformPorts;
use app::Point;
use app::ProjectLocation;
use app::Viewport;
use app::WorkspacePath;
use logging::LogConfig;

static LOCK: Mutex<()> = Mutex::new(());
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();

fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime")
    })
}

fn app() -> AppHandle {
    APP.get_or_init(|| {
        let root = tempfile::tempdir().expect("root");
        let data = root.path().join("data");
        let installation = root.path().join("installation");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&installation).expect("installation");
        let config = AppConfig::new(
            data,
            installation,
            LogConfig::new(root.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(runtime().handle().clone());
        let app = runtime()
            .block_on(App::start(config, PlatformPorts::default()))
            .expect("app");
        let handle = app.handle();
        std::mem::forget(root);
        std::mem::forget(app);
        handle
    })
    .clone()
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

fn project_with_canvases(names: &[&str]) -> tempfile::TempDir {
    let project = tempfile::tempdir().expect("project");
    let bytes = CanvasDocument::new().to_bytes().expect("canvas");
    for name in names {
        std::fs::write(project.path().join(name), &bytes).expect("canvas file");
    }
    project
}

fn big_canvas(count: usize) -> Vec<u8> {
    let nodes = (0..count)
        .map(|index| {
            serde_json::json!({
                "id": format!("n{index}"),
                "type": "testNode",
                "position": {"x": index as f64, "y": 0},
                "data": {"label": format!("n{index}")}
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }))
    .expect("canvas")
}

#[test]
fn async_methods_work_outside_tokio() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let project = project_with_canvases(&["画布1.json"]);
    let summary = futures::executor::block_on(
        handle.open_project(ProjectLocation::new(project.path().to_path_buf())),
    )
    .expect("open");
    assert_eq!(
        summary.name(),
        project
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref()
    );
    let projects = futures::executor::block_on(handle.list_projects()).expect("list");
    let canonical = project.path().canonicalize().expect("canonical");
    assert!(projects.iter().any(|entry| entry.directory() == canonical));
    let entries =
        futures::executor::block_on(handle.list_project_entries(&path(""))).expect("entries");
    assert!(
        entries
            .iter()
            .any(|entry| entry.path().as_str() == "画布1.json")
    );
    let bytes =
        futures::executor::block_on(handle.read_project_file(&path("画布1.json"))).expect("read");
    assert!(!bytes.is_empty());
    assert!(
        futures::executor::block_on(handle.list_skills())
            .expect("skills")
            .is_empty()
    );
    assert!(
        futures::executor::block_on(handle.list_agent_sessions())
            .expect("sessions")
            .is_empty()
    );
    assert!(
        futures::executor::block_on(handle.automations())
            .expect("automations")
            .is_empty()
    );
    let settings = futures::executor::block_on(handle.connector_settings()).expect("settings");
    let updated = futures::executor::block_on(handle.apply_connector_settings(
        settings.revision().clone(),
        app::ConnectorSettingsChange::new(serde_json::json!({
            "action": "replace_web_fetch",
            "web_fetch": {"max_chars": 20000, "timeout_ms": 15000, "network": "direct"}
        })),
    ))
    .expect("apply settings");
    assert_eq!(updated.settings()["web_fetch"]["max_chars"], 20000);
    futures::executor::block_on(handle.close_connector_clients()).expect("close connectors");
    runtime().block_on(handle.close_project()).expect("close");
}

#[test]
fn long_command_does_not_block_other_slots_or_subscribe() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let project = project_with_canvases(&["small.json"]);
    std::fs::write(project.path().join("big.json"), big_canvas(2000)).expect("big");
    runtime()
        .block_on(handle.open_project(ProjectLocation::new(project.path().to_path_buf())))
        .expect("open");
    let big = runtime()
        .block_on(handle.open_canvas(&path("big.json")))
        .expect("big canvas");
    let small = runtime()
        .block_on(handle.open_canvas(&path("small.json")))
        .expect("small canvas");
    let moves = (0..1000)
        .map(|index| {
            (
                NodeId::parse(&format!("n{index}")).expect("node"),
                Point::new(index as f64, 10.0).expect("point"),
            )
        })
        .collect::<Vec<_>>();
    let applying = {
        let handle = handle.clone();
        let id = *big.id();
        runtime().spawn(async move {
            handle
                .apply_canvas(&id, CanvasCommand::MoveNodes { moves })
                .await
        })
    };
    runtime().block_on(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        for _ in 0..20 {
            let _ = handle.canvas_view(small.id()).expect("view");
            let _ = handle.subscribe();
            tokio::task::yield_now().await;
        }
        applying.await.expect("join").expect("command");
    });
    let view = handle.canvas_view(small.id()).expect("view");
    assert_eq!(view.edit_revision(), 0);
    runtime().block_on(handle.close_project()).expect("close");
}

#[test]
fn canvas_view_shares_published_snapshot() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let project = project_with_canvases(&["shared.json"]);
    runtime()
        .block_on(handle.open_project(ProjectLocation::new(project.path().to_path_buf())))
        .expect("open");
    let view = runtime()
        .block_on(handle.open_canvas(&path("shared.json")))
        .expect("canvas");
    let id = *view.id();
    let first = handle.canvas_view(&id).expect("first");
    let second = handle.canvas_view(&id).expect("second");
    assert!(std::sync::Arc::ptr_eq(
        &first.shared_document(),
        &second.shared_document()
    ));
    let before = first.document().viewport().x();
    runtime()
        .block_on(handle.apply_canvas(
            &id,
            CanvasCommand::SetViewport {
                viewport: Viewport::new(1.0, 2.0, 1.0).expect("viewport"),
            },
        ))
        .expect("command");
    let after = handle.canvas_view(&id).expect("after");
    assert!(!std::sync::Arc::ptr_eq(
        &second.shared_document(),
        &after.shared_document()
    ));
    assert_eq!(first.document().viewport().x(), before);
    assert_eq!(second.document().viewport().x(), before);
    runtime().block_on(handle.close_project()).expect("close");
}

#[test]
#[ignore]
fn measure_canvas_slot_latency() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    for count in [2000_usize, 5000] {
        let project = tempfile::tempdir().expect("project");
        std::fs::write(project.path().join("big.json"), big_canvas(count)).expect("big");
        runtime()
            .block_on(handle.open_project(ProjectLocation::new(project.path().to_path_buf())))
            .expect("open");
        let view = runtime()
            .block_on(handle.open_canvas(&path("big.json")))
            .expect("canvas");
        let id = *view.id();
        let mut apply = Vec::new();
        let mut read = Vec::new();
        let mut subscribe = Vec::new();
        for step in 0..5 {
            let started = std::time::Instant::now();
            runtime()
                .block_on(handle.apply_canvas(
                    &id,
                    CanvasCommand::MoveNodes {
                        moves: vec![(
                            NodeId::parse("n0").expect("node"),
                            Point::new(step as f64, 10.0).expect("point"),
                        )],
                    },
                ))
                .expect("command");
            apply.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = std::time::Instant::now();
            let _ = handle.canvas_view(&id).expect("view");
            read.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = std::time::Instant::now();
            let _ = handle.subscribe();
            subscribe.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        for (name, times) in [
            ("apply", &mut apply),
            ("view", &mut read),
            ("subscribe", &mut subscribe),
        ] {
            times.sort_by(|left, right| left.total_cmp(right));
            println!(
                "name={name} nodes={count} median_ms={:.3}",
                times[times.len() / 2]
            );
        }
        runtime().block_on(handle.close_project()).expect("close");
        drop(project);
    }
}
