use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, AppHandle, CanvasNode, CanvasNodeData, NewSemanticProject, NoteContent,
    PlatformPorts, Point, ProjectLocation, SemanticCanvasEdit, ViewPatch,
};
use logging::LogConfig;
use types::CancellationToken;
use workspace::WorkspacePath;

const CHILD_MODE: &str = "OPENFLOW_APP_LOCK_TEST";
const CHILD_ROOT: &str = "OPENFLOW_APP_LOCK_TEST_ROOT";
const READY: &str = "holder-ready";
const RELEASE: &str = "holder-release";
const CLOSED: &str = "holder-closed";
const SHARED: &str = "shared";
const OWN: &str = "own";
const CANVAS: &str = "canvases/main/canvas.json";
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);

#[tokio::test]
async fn lock_contention_across_instances() {
    let root = tempfile::tempdir().expect("temporary root");
    prepare_projects(root.path()).await;
    for directory in [
        root.path().join("home"),
        root.path().join("local"),
        root.path().join("state"),
    ] {
        fs::create_dir_all(directory).expect("environment directory");
    }
    let holder = spawn_child("holder", "lock_holder_child", root.path());
    let holder = wait_for_ready(holder, &root.path().join(READY));
    let contender = spawn_child("contender", "lock_contender_child", root.path());
    assert_child(contender);
    assert_child(holder);
    assert!(
        root.path().join(RELEASE).exists(),
        "contender did not release the holder"
    );
    assert!(
        root.path().join(CLOSED).exists(),
        "holder did not close the shared project"
    );
}

async fn prepare_projects(root: &Path) {
    let data = root.join("setup-data");
    let installation = root.join("setup-installation");
    for directory in [&data, &installation] {
        fs::create_dir_all(directory).expect("setup directory");
    }
    let mut app = App::start(
        AppConfig::new(
            data.clone(),
            installation,
            LogConfig::new(data.join("logs"), "test").with_stderr(false),
        ),
        PlatformPorts::default(),
    )
    .await
    .expect("setup app");
    for name in [SHARED, OWN] {
        let directory = root.join(name);
        fs::create_dir(&directory).expect("project directory");
        app.handle()
            .create_semantic_project(NewSemanticProject::new(directory, name))
            .await
            .expect("prepare semantic project");
    }
    app.shutdown().await.expect("setup shutdown");
}

fn spawn_child(mode: &str, test: &str, root: &Path) -> Child {
    let test = format!("lock_contention::{test}");
    Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", test.as_str(), "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_ROOT, root)
        .env("HOME", root.join("home"))
        .env("LOCALAPPDATA", root.join("local"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env_remove("OPENFLOW_LOG")
        .env_remove("OPENFLOW_DATA_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lock contention child")
}

fn wait_for_ready(mut holder: Child, marker: &Path) -> Child {
    let deadline = Instant::now() + CHILD_TIMEOUT;
    while !marker.exists() {
        if holder.try_wait().expect("holder status").is_some() {
            let output = holder.wait_with_output().expect("read holder results");
            panic!(
                "lock holder exited before taking the lease\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        if Instant::now() >= deadline {
            holder.kill().expect("stop hung holder");
            holder.wait().expect("reap hung holder");
            panic!("lock holder did not take the lease before the deadline");
        }
        thread::sleep(Duration::from_millis(10));
    }
    holder
}

fn assert_child(mut child: Child) {
    let deadline = Instant::now() + CHILD_TIMEOUT;
    while child.try_wait().expect("child status").is_none() {
        if Instant::now() >= deadline {
            child.kill().expect("stop hung child");
            child.wait().expect("reap hung child");
            panic!("lock contention child did not complete before the deadline");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("read child results");
    assert!(
        output.status.success(),
        "lock contention child failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn child_root(mode: &str) -> Option<PathBuf> {
    if std::env::var(CHILD_MODE).as_deref() != Ok(mode) {
        return None;
    }
    Some(PathBuf::from(
        std::env::var_os(CHILD_ROOT).expect("child root"),
    ))
}

async fn start_app(root: &Path, role: &str) -> App {
    let data = root.join(format!("{role}-data"));
    let installation = root.join(format!("{role}-installation"));
    for directory in [&data, &installation] {
        fs::create_dir_all(directory).expect("application directory");
    }
    App::start(
        AppConfig::new(
            data.clone(),
            installation,
            LogConfig::new(data.join("logs"), "test").with_stderr(false),
        ),
        PlatformPorts::default(),
    )
    .await
    .expect("start app")
}

fn note_node(text: &str) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::new(),
        CanvasNodeData::Note(NoteContent::new(text.to_owned())),
        Point::new(32.0, 24.0).expect("point"),
    )
}

async fn edit_canvas(handle: &AppHandle, path: &WorkspacePath) -> u64 {
    let view = handle
        .open_semantic_canvas(path)
        .await
        .expect("open own canvas");
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(path.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 0,
                    node: note_node("lease"),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("edit own canvas");
    handle
        .semantic_snapshot()
        .expect("semantic snapshot")
        .version()
}

#[tokio::test]
async fn lock_holder_child() {
    let Some(root) = child_root("holder") else {
        return;
    };
    let mut app = start_app(&root, "holder").await;
    let handle = app.handle();
    handle
        .open_project(ProjectLocation::new(root.join(SHARED)))
        .await
        .expect("hold the shared project lease");
    fs::write(root.join(READY), b"ready").expect("ready marker");
    let deadline = Instant::now() + CHILD_TIMEOUT;
    while !root.join(RELEASE).exists() {
        assert!(
            Instant::now() < deadline,
            "the competing instance did not release the holder"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    handle
        .close_project()
        .await
        .expect("release the shared project lease");
    fs::write(root.join(CLOSED), b"closed").expect("closed marker");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn lock_contender_child() {
    let Some(root) = child_root("contender") else {
        return;
    };
    let mut app = start_app(&root, "contender").await;
    let handle = app.handle();
    let own = root.join(OWN).canonicalize().expect("own project");
    let shared = root.join(SHARED).canonicalize().expect("shared project");
    handle
        .open_project(ProjectLocation::new(root.join(OWN)))
        .await
        .expect("open own project");
    let canvas = WorkspacePath::parse(CANVAS).expect("canvas path");
    let snapshot_version = edit_canvas(&handle, &canvas).await;

    let error = handle
        .open_project(ProjectLocation::new(root.join(SHARED)))
        .await
        .expect_err("contended project opens while another instance holds it");
    assert_eq!(error.code().as_str(), "workspace.project_in_use");
    let snapshot = handle.subscribe().0;
    assert_eq!(
        snapshot.project().expect("retained project").directory(),
        own.as_path()
    );
    assert_eq!(
        handle
            .semantic_snapshot()
            .expect("retained snapshot")
            .version(),
        snapshot_version
    );
    assert!(
        !handle
            .list_projects()
            .await
            .expect("project list")
            .iter()
            .any(|project| project.directory() == shared.as_path())
    );

    fs::write(root.join(RELEASE), b"release").expect("release marker");
    let deadline = Instant::now() + CHILD_TIMEOUT;
    loop {
        match handle
            .open_project(ProjectLocation::new(root.join(SHARED)))
            .await
        {
            Ok(summary) => {
                assert_eq!(summary.directory(), shared.as_path());
                break;
            }
            Err(error) => {
                assert_eq!(error.code().as_str(), "workspace.project_in_use");
                assert!(
                    Instant::now() < deadline,
                    "shared project lease was not released"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
    app.shutdown().await.expect("shutdown");
}
