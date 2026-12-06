use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, AppHandle, CanvasCommand, CanvasDocument, NewProject, PendingAgentMessage,
    PlatformPorts, ProjectLocation, Viewport,
};
use canvas::CanvasSession;
use logging::LogConfig;
use workspace::WorkspacePath;

const CHILD_MODE: &str = "OPENFLOW_APP_PROJECT_LIFECYCLE_TEST";
const CHILD_ROOT: &str = "OPENFLOW_APP_PROJECT_LIFECYCLE_ROOT";
const CANVAS: &str = "画布1.json";

#[test]
fn create_empty_non_empty_and_with_message() {
    run_child("create", "create_empty_non_empty_and_with_message_child");
}

#[test]
fn relocate_replaces_recent_entry() {
    run_child("relocate", "relocate_replaces_recent_entry_child");
}

#[test]
fn forget_keeps_files_and_rejects_open_project() {
    run_child(
        "forget",
        "forget_keeps_files_and_rejects_open_project_child",
    );
}

#[test]
fn leave_waits_and_cancels_in_flight_operations() {
    run_child(
        "leave",
        "leave_waits_and_cancels_in_flight_operations_child",
    );
}

#[test]
fn discard_then_close() {
    run_child("discard", "discard_then_close_child");
}

fn run_child(mode: &str, test: &str) {
    let root = tempfile::tempdir().expect("temporary root");
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_ROOT, root.path())
        .env("HOME", root.path().join("home"))
        .env("LOCALAPPDATA", root.path().join("local"))
        .env("XDG_STATE_HOME", root.path().join("state"))
        .env_remove("OPENFLOW_LOG")
        .env_remove("OPENFLOW_DATA_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lifecycle child");
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("child status").is_none() {
        if Instant::now() >= deadline {
            child.kill().expect("stop hung lifecycle child");
            child.wait().expect("reap hung lifecycle child");
            panic!("project lifecycle child did not complete before deadline");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("read child results");
    assert!(
        output.status.success(),
        "project lifecycle child failed\n{}\n{}",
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

async fn start_app(root: &Path) -> App {
    let data = root.join("data");
    let installation = root.join("installation");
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

fn empty_canvas() -> Vec<u8> {
    CanvasDocument::new().to_bytes().expect("empty canvas")
}

fn viewport(x: f64) -> CanvasCommand {
    CanvasCommand::SetViewport {
        viewport: Viewport::new(x, 0.0, 1.0).expect("viewport"),
    }
}

fn external_canvas(x: f64) -> Vec<u8> {
    let mut session = CanvasSession::open(CanvasDocument::new());
    session.apply(viewport(x)).expect("external edit");
    session.document().to_bytes().expect("external canvas")
}

fn project_directory(root: &Path, name: &str) -> PathBuf {
    let directory = root.join(name);
    fs::create_dir(&directory).expect("project directory");
    fs::write(directory.join(CANVAS), empty_canvas()).expect("initial canvas");
    directory
}

async fn listed(handle: &AppHandle, directory: &Path) -> bool {
    handle
        .list_projects()
        .await
        .expect("project list")
        .iter()
        .any(|project| project.directory() == directory)
}

#[tokio::test]
async fn create_empty_non_empty_and_with_message_child() {
    let Some(root) = child_root("create") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();

    let empty = root.join("empty");
    fs::create_dir(&empty).expect("empty project directory");
    let summary = handle
        .create_project(NewProject::new(empty.clone()))
        .await
        .expect("create empty project");
    let canonical = empty.canonicalize().expect("canonical empty project");
    assert_eq!(summary.directory(), canonical.as_path());
    assert_eq!(
        fs::read(empty.join(CANVAS)).expect("created canvas"),
        empty_canvas()
    );
    assert_eq!(
        handle
            .subscribe()
            .0
            .project()
            .expect("created project is open")
            .directory(),
        canonical.as_path()
    );
    assert!(listed(&handle, &canonical).await);
    assert!(handle.take_pending_agent_message().is_none());
    handle.close_project().await.expect("close created project");

    let full = root.join("full");
    fs::create_dir(&full).expect("existing project directory");
    fs::write(full.join("notes.txt"), b"existing").expect("existing file");
    let summary = handle
        .create_project(NewProject::new(full.clone()))
        .await
        .expect("open existing project");
    assert_eq!(summary.name(), "full");
    assert!(!full.join(CANVAS).exists());
    handle
        .close_project()
        .await
        .expect("close existing project");

    let error = handle
        .create_project(
            NewProject::new(full.clone()).with_message(PendingAgentMessage::new("hello")),
        )
        .await
        .expect_err("message requires an empty folder");
    assert_eq!(error.code().as_str(), "app.project_not_empty");
    assert!(!full.join(CANVAS).exists());

    let message_directory = root.join("message");
    fs::create_dir(&message_directory).expect("message project directory");
    handle
        .create_project(
            NewProject::new(message_directory.clone())
                .with_message(PendingAgentMessage::new("hello")),
        )
        .await
        .expect("create project with message");
    assert_eq!(
        fs::read(message_directory.join(CANVAS)).expect("created canvas"),
        empty_canvas()
    );
    let message = handle
        .take_pending_agent_message()
        .expect("pending agent message");
    assert_eq!(message.content(), "hello");
    assert!(handle.take_pending_agent_message().is_none());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn relocate_replaces_recent_entry_child() {
    let Some(root) = child_root("relocate") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let first = project_directory(&root, "first");
    let second = project_directory(&root, "second");

    handle
        .open_project(ProjectLocation::new(first.clone()))
        .await
        .expect("open first project");
    handle
        .open_project(ProjectLocation::new(second.clone()))
        .await
        .expect("open second project");
    handle.close_project().await.expect("close second project");

    let canonical_first = first.canonicalize().expect("canonical first project");
    let moved = root.join("moved");
    fs::rename(&first, &moved).expect("move project directory");
    let summary = handle
        .relocate_project(&first, ProjectLocation::new(moved.clone()))
        .await
        .expect("relocate project");
    let canonical_moved = moved.canonicalize().expect("canonical moved project");
    assert_eq!(summary.directory(), canonical_moved.as_path());

    let projects = handle.list_projects().await.expect("project list");
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].directory(), canonical_moved.as_path());
    assert!(
        !projects
            .iter()
            .any(|project| project.directory() == canonical_first.as_path())
    );
    handle
        .open_canvas(&WorkspacePath::parse(CANVAS).expect("canvas path"))
        .await
        .expect("relocated project opens its canvas");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn forget_keeps_files_and_rejects_open_project_child() {
    let Some(root) = child_root("forget") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let project = project_directory(&root, "project");
    let canonical = project.canonicalize().expect("canonical project");

    handle
        .open_project(ProjectLocation::new(project.clone()))
        .await
        .expect("open project");
    let error = handle
        .forget_project(&project)
        .await
        .expect_err("open project cannot be forgotten");
    assert_eq!(error.code().as_str(), "app.project_is_open");
    assert!(project.join(CANVAS).exists());
    handle.close_project().await.expect("close project");

    handle
        .forget_project(&project)
        .await
        .expect("forget closed project");
    assert!(!listed(&handle, &canonical).await);
    assert_eq!(
        fs::read(project.join(CANVAS)).expect("forgotten canvas remains"),
        empty_canvas()
    );

    handle
        .open_project(ProjectLocation::new(project))
        .await
        .expect("forgotten project still opens");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn leave_waits_and_cancels_in_flight_operations_child() {
    let Some(root) = child_root("leave") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let project = project_directory(&root, "project");
    handle
        .open_project(ProjectLocation::new(project))
        .await
        .expect("open project");

    tokio::time::pause();
    let cancellable = handle
        .begin_in_flight_operation(true)
        .expect("cancellable operation");
    let write = handle
        .begin_in_flight_operation(false)
        .expect("non-cancellable write");
    let closer = {
        let handle = handle.clone();
        tokio::spawn(async move { handle.close_project_discarding_unsaved().await })
    };
    loop {
        match handle.begin_in_flight_operation(false) {
            Ok(operation) => {
                drop(operation);
                tokio::task::yield_now().await;
            }
            Err(error) => {
                assert_eq!(error.code().as_str(), "app.shutdown_in_progress");
                break;
            }
        }
    }
    tokio::time::advance(Duration::from_secs(9)).await;
    assert!(!cancellable.cancellation().is_cancelled());
    assert!(!closer.is_finished());
    tokio::time::advance(Duration::from_secs(2)).await;
    for _ in 0..64 {
        if cancellable.cancellation().is_cancelled() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(cancellable.cancellation().is_cancelled());
    assert!(!write.cancellation().is_cancelled());
    assert!(!closer.is_finished());

    drop(cancellable);
    tokio::task::yield_now().await;
    assert!(!closer.is_finished());
    drop(write);
    closer
        .await
        .expect("join discarding close")
        .expect("discarding close");
    assert!(handle.subscribe().0.project().is_none());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discard_then_close_child() {
    let Some(root) = child_root("discard") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let project = project_directory(&root, "project");
    let canvas_path = project.join(CANVAS);
    handle
        .open_project(ProjectLocation::new(project.clone()))
        .await
        .expect("open project");
    let canvas = handle
        .open_canvas(&WorkspacePath::parse(CANVAS).expect("canvas path"))
        .await
        .expect("open canvas");

    tokio::time::pause();
    handle
        .apply_canvas(canvas.id(), viewport(50.0))
        .await
        .expect("local edit");
    let external = external_canvas(200.0);
    fs::write(&canvas_path, &external).expect("external edit");
    let error = handle
        .close_project()
        .await
        .expect_err("conflicting save keeps the project open");
    assert_eq!(error.code().as_str(), "app.conflict");
    assert!(handle.subscribe().0.project().is_some());
    assert_eq!(
        handle
            .canvas_view(canvas.id())
            .expect("retained edit")
            .document()
            .viewport()
            .x(),
        50.0
    );
    assert_eq!(fs::read(&canvas_path).expect("external canvas"), external);

    handle
        .close_project_discarding_unsaved()
        .await
        .expect("discard unsaved edits and close");
    assert!(handle.subscribe().0.project().is_none());
    assert_eq!(fs::read(&canvas_path).expect("external canvas"), external);
    assert_eq!(
        handle
            .canvas_view(canvas.id())
            .expect_err("closed project has no canvas")
            .code()
            .as_str(),
        "app.no_project"
    );

    handle
        .open_project(ProjectLocation::new(project))
        .await
        .expect("reopen project");
    let reopened = handle
        .open_canvas(&WorkspacePath::parse(CANVAS).expect("canvas path"))
        .await
        .expect("reopen canvas");
    assert_eq!(reopened.document().viewport().x(), 200.0);

    app.shutdown().await.expect("shutdown");
}
