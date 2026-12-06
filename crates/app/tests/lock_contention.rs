use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, CanvasCommand, CanvasDocument, PlatformPorts, ProjectLocation, Viewport,
};
use logging::LogConfig;
use workspace::WorkspacePath;

const CHILD_MODE: &str = "OPENFLOW_APP_LOCK_TEST";
const CHILD_ROOT: &str = "OPENFLOW_APP_LOCK_TEST_ROOT";
const READY: &str = "holder-ready";
const RELEASE: &str = "holder-release";
const CLOSED: &str = "holder-closed";
const SHARED: &str = "shared";
const OWN: &str = "own";
const CANVAS: &str = "Canvas.json";
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);

#[test]
fn lock_contention_across_instances() {
    let root = tempfile::tempdir().expect("temporary root");
    project(root.path(), SHARED);
    project(root.path(), OWN);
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

fn spawn_child(mode: &str, test: &str, root: &Path) -> Child {
    Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", test, "--nocapture"])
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

fn project(root: &Path, name: &str) {
    let directory = root.join(name);
    fs::create_dir(&directory).expect("project directory");
    fs::write(
        directory.join(CANVAS),
        CanvasDocument::new().to_bytes().expect("empty canvas"),
    )
    .expect("project canvas");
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
    let canvas = handle
        .open_canvas(&WorkspacePath::parse(CANVAS).expect("canvas path"))
        .await
        .expect("open own canvas");
    handle
        .apply_canvas(
            canvas.id(),
            CanvasCommand::SetViewport {
                viewport: Viewport::new(32.0, 0.0, 1.0).expect("viewport"),
            },
        )
        .await
        .expect("edit own canvas");
    let revision = handle
        .canvas_view(canvas.id())
        .expect("own session")
        .edit_revision();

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
            .canvas_view(canvas.id())
            .expect("retained canvas")
            .edit_revision(),
        revision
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
