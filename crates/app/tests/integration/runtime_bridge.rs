use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

use app::App;
use app::AppConfig;
use app::AppHandle;
use app::CanvasNode;
use app::CanvasNodeData;
use app::CostReminder;
use app::FileManager;
use app::MediaProviderChange;
use app::ModelConfig;
use app::NewSemanticProject;
use app::NodeId;
use app::NoteContent;
use app::PersonalizationDocument;
use app::PlatformPorts;
use app::Point;
use app::PortFuture;
use app::ProjectLocation;
use app::Protocol;
use app::ProviderConfig;
use app::SemanticCanvasCreation;
use app::SemanticCanvasEdit;
use app::TextProviderChange;
use app::ViewPatch;
use app::WorkspacePath;
use futures::executor::block_on;
use logging::LogConfig;
use types::CancellationToken;
use workspace::{Workspace, WorkspaceRoot, WriteMode};

static LOCK: Mutex<()> = Mutex::new(());
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();

struct TestFileManager;

impl FileManager for TestFileManager {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), app::AppError>> {
        Box::pin(async move {
            WorkspaceRoot::open(&path).await?;
            Ok(())
        })
    }
}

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
        let ports = PlatformPorts::default().with_file_manager(Arc::new(TestFileManager));
        let app = runtime().block_on(App::start(config, ports)).expect("app");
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

fn create_project(handle: &AppHandle, root: &Path, name: &str) -> PathBuf {
    let directory = root.join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    block_on(handle.create_semantic_project(NewSemanticProject::new(directory.clone(), name)))
        .expect("create semantic project");
    directory
}

fn note_node(text: &str, x: f64) -> CanvasNode {
    CanvasNode::new(
        NodeId::new(),
        CanvasNodeData::Note(NoteContent::new(text.to_owned())),
        Point::new(x, 10.0).expect("point"),
    )
}

async fn add_note(handle: &AppHandle, canvas: &WorkspacePath, text: &str) -> u64 {
    let view = handle
        .open_semantic_canvas(canvas)
        .await
        .expect("open canvas");
    let receipt = handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 0,
                    node: note_node(text, 0.0),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("add note");
    receipt.snapshot_version()
}

fn big_canvas(count: usize) -> Vec<u8> {
    let nodes = (0..count)
        .map(|index| {
            serde_json::json!({
                "id": format!("n{index}"),
                "type": "note",
                "position": {"x": index as f64, "y": 0},
                "data": {"text": format!("n{index}")}
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "big",
        "name": "Big",
        "layout": {},
        "nodes": nodes
    }))
    .expect("canvas")
}

#[test]
fn async_methods_work_outside_tokio() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();

    let project = tempfile::tempdir().expect("project");
    let directory = project.path().canonicalize().expect("canonical");
    let error =
        futures::executor::block_on(handle.open_project(ProjectLocation::new(directory.clone())))
            .expect_err("an arbitrary directory is not a project");
    assert_eq!(error.code().as_str(), "project_model.unsupported_project");

    let project = tempfile::tempdir().expect("project");
    let directory = create_project(&handle, project.path(), "bridge");
    let summary =
        futures::executor::block_on(handle.open_project(ProjectLocation::new(directory.clone())))
            .expect("open");
    assert_eq!(summary.name(), "bridge");
    let projects = futures::executor::block_on(handle.list_projects()).expect("list");
    let canonical = directory.canonicalize().expect("canonical");
    assert!(projects.iter().any(|entry| entry.directory() == canonical));
    let entries =
        futures::executor::block_on(handle.list_project_entries(&path(""))).expect("entries");
    assert!(
        entries
            .iter()
            .any(|entry| entry.path().as_str() == "canvases")
    );
    let bytes = futures::executor::block_on(handle.read_project_file(&path("canvases/main/canvas.json")))
        .expect("read");
    assert!(!bytes.is_empty());
    assert!(
        futures::executor::block_on(handle.list_skills())
            .expect("skills")
            .iter()
            .any(|skill| skill.name == "protocol/entity")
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
fn settings_and_personalization_work_outside_tokio() -> Result<(), Box<dyn std::error::Error>> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let media = block_on(handle.media_provider_settings())?;
    block_on(handle.apply_media_provider_settings(
        media.revision().clone(),
        MediaProviderChange::SetCostReminder {
            provider: "test-provider".to_owned(),
            reminder: CostReminder::new(true, 1.0),
        },
    ))?;
    let text = block_on(handle.text_provider_settings())?;
    let config = ProviderConfig::new(
        "test-provider",
        "https://example.com/v1".parse()?,
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
    let applied = block_on(handle.apply_text_provider_settings(
        text.revision().clone(),
        TextProviderChange::Upsert {
            config,
            api_key: None,
        },
    ))?;
    assert_eq!(applied.providers().len(), 1);
    assert_eq!(block_on(handle.text_model_choices())?.len(), 1);

    let target = PersonalizationDocument::Memory;
    let initial = block_on(handle.personalization_document(target))?;
    let saved = block_on(handle.save_personalization_document(
        target,
        initial.revision(),
        "Memory test".to_owned(),
    ))?;
    assert_eq!(saved.content(), "Memory test");
    block_on(handle.delete_local_memory())?;
    assert!(!block_on(handle.personalization_document(target))?.exists());
    Ok(())
}

#[test]
fn project_methods_work_outside_tokio() -> Result<(), Box<dyn std::error::Error>> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let project = tempfile::tempdir().expect("project");
    let directory = create_project(&handle, project.path(), "overview");
    block_on(handle.open_project(ProjectLocation::new(directory.clone())))?;
    assert_eq!(
        block_on(handle.project_overview(&directory))?.canvas_count(),
        1
    );
    assert_eq!(
        block_on(handle.rename_project(&directory, "Renamed"))?.name(),
        "Renamed"
    );
    block_on(handle.reveal_registered_project(&directory))?;
    block_on(handle.reveal_storage_path(handle.storage_paths().data().to_path_buf()))?;
    block_on(handle.close_project())?;
    Ok(())
}

#[test]
fn long_transaction_does_not_block_reads_or_subscribe() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();

    let project = tempfile::tempdir().expect("project");
    let directory = create_project(&handle, project.path(), "long");
    let big = path("canvases/big/canvas.json");
    let small = path("canvases/small/canvas.json");
    runtime()
        .block_on(handle.open_project(ProjectLocation::new(directory.clone())))
        .expect("open");
    runtime()
        .block_on(handle.create_semantic_canvas(
            SemanticCanvasCreation::new(small.clone(), "small", "Small"),
            CancellationToken::new(),
        ))
        .expect("small canvas");
    let workspace = Workspace::new(
        runtime()
            .block_on(WorkspaceRoot::open(&directory))
            .expect("root"),
    );
    std::fs::create_dir_all(directory.join("canvases/big")).expect("big canvas directory");
    runtime()
        .block_on(workspace.write(&big, &big_canvas(2000), WriteMode::CreateNew))
        .expect("big canvas");
    let view = runtime()
        .block_on(handle.open_semantic_canvas(&big))
        .expect("big view");
    let moves = (0..1000)
        .map(|index| ViewPatch::MoveNode {
            node: NodeId::parse(&format!("n{index}")).expect("node"),
            position: Point::new(index as f64, 10.0).expect("point"),
        })
        .collect::<Vec<_>>();
    let applying = {
        let handle = handle.clone();
        let big = big.clone();
        let revision = view.revision().clone();
        runtime().spawn(async move {
            handle
                .apply_semantic_canvas_edit(
                    SemanticCanvasEdit::new(big)
                        .expected_revision(revision)
                        .with_patches(moves),
                    CancellationToken::new(),
                )
                .await
        })
    };
    runtime().block_on(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let small_view = handle
            .open_semantic_canvas(&small)
            .await
            .expect("small canvas stays readable");
        assert_eq!(small_view.document().nodes().len(), 0);
        for _ in 0..20 {
            let _ = handle.semantic_snapshot().expect("snapshot");
            let _ = handle.subscribe();
            tokio::task::yield_now().await;
        }
        applying.await.expect("join").expect("command");
    });
    let version = handle
        .semantic_snapshot()
        .expect("semantic snapshot")
        .version();
    assert!(version > 0);
    runtime().block_on(handle.close_project()).expect("close");
}

#[test]
fn semantic_snapshot_sharing_is_stable_between_transactions() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    let project = tempfile::tempdir().expect("project");
    let directory = create_project(&handle, project.path(), "shared");
    runtime()
        .block_on(handle.open_project(ProjectLocation::new(directory.clone())))
        .expect("open");
    let first = handle.semantic_snapshot().expect("first");
    let second = handle.semantic_snapshot().expect("second");
    assert!(Arc::ptr_eq(&first, &second));
    let before = first.version();
    let after_version = runtime().block_on(add_note(&handle, &path("canvases/main/canvas.json"), "note"));
    let after = handle.semantic_snapshot().expect("after");
    assert!(!Arc::ptr_eq(&first, &after));
    assert!(after_version > before);
    assert_eq!(after.version(), after_version);
    assert_eq!(first.version(), before);
    runtime().block_on(handle.close_project()).expect("close");
}

#[test]
#[ignore]
fn measure_semantic_canvas_latency() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = app();
    for count in [2000_usize, 5000] {
        let project = tempfile::tempdir().expect("project");
        let directory = create_project(&handle, project.path(), &format!("measure-{count}"));
        runtime()
            .block_on(handle.open_project(ProjectLocation::new(directory)))
            .expect("open");
        let canvas = path("canvases/main/canvas.json");
        let mut apply = Vec::new();
        let mut read = Vec::new();
        let mut subscribe = Vec::new();
        for step in 0..5 {
            let started = std::time::Instant::now();
            runtime().block_on(add_note(&handle, &canvas, &format!("step-{step}")));
            apply.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = std::time::Instant::now();
            let _ = handle.semantic_snapshot().expect("snapshot");
            read.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = std::time::Instant::now();
            let _ = handle.subscribe();
            subscribe.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        for (name, times) in [
            ("apply", &mut apply),
            ("snapshot", &mut read),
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
