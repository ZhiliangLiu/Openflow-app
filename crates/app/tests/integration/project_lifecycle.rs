use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, AppHandle, NewSemanticProject, PendingAgentMessage, PlatformPorts,
    ProjectLocation,
};
use logging::LogConfig;
use workspace::WorkspacePath;

const CHILD_MODE: &str = "OPENFLOW_APP_PROJECT_LIFECYCLE_TEST";
const CHILD_ROOT: &str = "OPENFLOW_APP_PROJECT_LIFECYCLE_ROOT";
const CANVAS: &str = "canvases/main/canvas.json";

#[test]
fn create_empty_non_empty_and_with_message() {
    run_child("create", "create_empty_non_empty_and_with_message_child");
}

#[test]
fn create_ignores_os_metadata() {
    run_child("metadata", "create_ignores_os_metadata_child");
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

fn run_child(mode: &str, test: &str) {
    let test = format!("project_lifecycle::{test}");
    let root = tempfile::tempdir().expect("temporary root");
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", test.as_str(), "--nocapture"])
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

fn project_directory(root: &Path, name: &str) -> PathBuf {
    let directory = root.join(name);
    fs::create_dir(&directory).expect("project directory");
    directory
}

async fn create_semantic_project(handle: &AppHandle, root: &Path, name: &str) -> PathBuf {
    let directory = project_directory(root, name);
    handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), name))
        .await
        .expect("create semantic project");
    directory
}

fn initial_canvas(directory: &Path) -> Vec<u8> {
    fs::read(directory.join(CANVAS)).expect("initial canvas")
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

    let empty = project_directory(&root, "empty");
    let summary = handle
        .create_semantic_project(NewSemanticProject::new(empty.clone(), "Empty"))
        .await
        .expect("create empty project");
    let canonical = empty.canonicalize().expect("canonical empty project");
    assert_eq!(summary.directory(), canonical.as_path());
    assert_eq!(summary.name(), "Empty");
    assert!(summary.project_id().is_some());
    assert!(empty.join("openflow.toml").exists());
    let canvas = initial_canvas(&empty);
    let document = app::CanvasDocumentV2::parse(&canvas).expect("initial semantic canvas");
    assert_eq!(document.id(), "main");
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

    let full = project_directory(&root, "full");
    fs::write(full.join("notes.txt"), b"existing").expect("existing file");
    let error = handle
        .create_semantic_project(NewSemanticProject::new(full.clone(), "Full"))
        .await
        .expect_err("a non-empty directory cannot become a project");
    assert_eq!(error.code().as_str(), "app.project_not_empty");
    let error = handle
        .open_project(ProjectLocation::new(full.clone()))
        .await
        .expect_err("a non-project directory is refused");
    assert_eq!(error.code().as_str(), "project_model.unsupported_project");
    assert!(!full.join("openflow.toml").exists());

    let message_directory = project_directory(&root, "message");
    handle
        .create_semantic_project(
            NewSemanticProject::new(message_directory.clone(), "Message")
                .with_message(PendingAgentMessage::new("hello")),
        )
        .await
        .expect("create project with message");
    assert!(message_directory.join("openflow.toml").exists());
    let message = handle
        .take_pending_agent_message()
        .expect("pending agent message");
    assert_eq!(message.content(), "hello");
    assert!(handle.take_pending_agent_message().is_none());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn create_ignores_os_metadata_child() {
    let Some(root) = child_root("metadata") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();

    let metadata = project_directory(&root, "metadata");
    for name in [
        ".DS_Store",
        ".localized",
        "Thumbs.db",
        "desktop.ini",
        "Icon\r",
    ] {
        fs::write(metadata.join(name), b"metadata").expect("metadata file");
    }
    handle
        .create_semantic_project(NewSemanticProject::new(metadata.clone(), "Metadata"))
        .await
        .expect("create project with only os metadata");
    assert!(metadata.join("openflow.toml").exists());
    handle
        .close_project()
        .await
        .expect("close metadata project");

    let hidden = project_directory(&root, "hidden");
    fs::write(hidden.join(".notes"), b"notes").expect("hidden file");
    let error = handle
        .create_semantic_project(NewSemanticProject::new(hidden.clone(), "Hidden"))
        .await
        .expect_err("a hidden non-metadata file blocks creation");
    assert_eq!(error.code().as_str(), "app.project_not_empty");
    assert!(!hidden.join("openflow.toml").exists());

    let directory = project_directory(&root, "directory");
    fs::create_dir(directory.join("assets")).expect("real directory");
    let error = handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), "Directory"))
        .await
        .expect_err("a real directory blocks creation");
    assert_eq!(error.code().as_str(), "app.project_not_empty");
    assert!(!directory.join("openflow.toml").exists());

    let mixed = project_directory(&root, "mixed");
    fs::write(mixed.join(".DS_Store"), b"metadata").expect("metadata file");
    fs::write(mixed.join("notes.txt"), b"notes").expect("real file");
    let error = handle
        .create_semantic_project(NewSemanticProject::new(mixed.clone(), "Mixed"))
        .await
        .expect_err("os metadata does not hide a real entry");
    assert_eq!(error.code().as_str(), "app.project_not_empty");
    assert!(!mixed.join("openflow.toml").exists());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn relocate_replaces_recent_entry_child() {
    let Some(root) = child_root("relocate") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let first = create_semantic_project(&handle, &root, "first").await;
    let first_canvas = initial_canvas(&first);
    let second = create_semantic_project(&handle, &root, "second").await;
    let canonical_second = second.canonicalize().expect("canonical second project");
    handle.close_project().await.expect("close second project");

    let canonical_first = first.canonicalize().expect("canonical first project");
    let moved = root.join("moved");
    fs::rename(&first, &moved).expect("move project directory");
    let summary = handle
        .relocate_semantic_project(&first, ProjectLocation::new(moved.clone()))
        .await
        .expect("relocate project");
    let canonical_moved = moved.canonicalize().expect("canonical moved project");
    assert_eq!(summary.directory(), canonical_moved.as_path());
    assert!(summary.project_id().is_some());

    let projects = handle.list_projects().await.expect("project list");
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].directory(), canonical_moved.as_path());
    assert!(
        !projects
            .iter()
            .any(|project| project.directory() == canonical_first.as_path())
    );
    assert!(
        projects
            .iter()
            .any(|project| project.directory() == canonical_second)
    );
    handle
        .open_semantic_canvas(&WorkspacePath::parse(CANVAS).expect("canvas path"))
        .await
        .expect("relocated project opens its canvas");
    assert_eq!(initial_canvas(&moved), first_canvas);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn forget_keeps_files_and_rejects_open_project_child() {
    let Some(root) = child_root("forget") else {
        return;
    };
    let mut app = start_app(&root).await;
    let handle = app.handle();
    let project = create_semantic_project(&handle, &root, "project").await;
    let canvas_before = initial_canvas(&project);
    let canonical = project.canonicalize().expect("canonical project");

    let error = handle
        .forget_project(&project)
        .await
        .expect_err("open project cannot be forgotten");
    assert_eq!(error.code().as_str(), "app.project_is_open");
    assert!(project.join("openflow.toml").exists());
    handle.close_project().await.expect("close project");

    handle
        .forget_project(&project)
        .await
        .expect("forget closed project");
    assert!(!listed(&handle, &canonical).await);
    assert_eq!(
        initial_canvas(&project),
        canvas_before,
        "forgotten canvas remains"
    );
    assert!(project.join("openflow.toml").exists());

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
    create_semantic_project(&handle, &root, "project").await;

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
