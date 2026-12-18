use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, FlushOutcome, NewSemanticProject, PlatformPorts, ProjectLocation, SettingsPatch,
};
use logging::{LogConfig, LogEvents};

use crate::common;

const CHILD_MODE: &str = "OPENFLOW_APP_STARTUP_TEST";
const CHILD_ROOT: &str = "OPENFLOW_APP_STARTUP_TEST_ROOT";
const STARTUP_FILE: &str = "openflow-startup-failure.txt";

#[tokio::test]
async fn logging_failure_degrades_and_writes_startup_file() {
    let root = tempfile::tempdir().expect("root");
    prepare_project(root.path()).await;
    let child = child("logging", "logging_child", root.path())
        .env("HOME", root.path().join("home"))
        .env("LOCALAPPDATA", root.path().join("local"))
        .env("XDG_STATE_HOME", root.path().join("state"))
        .spawn()
        .expect("start degraded logging child");
    assert_child(child);
}

#[tokio::test]
async fn lock_directory_failure_only_fails_open_project() {
    let root = tempfile::tempdir().expect("root");
    prepare_project(root.path()).await;
    let child = child("lock", "lock_child", root.path())
        .env_remove("HOME")
        .env_remove("LOCALAPPDATA")
        .env_remove("XDG_STATE_HOME")
        .spawn()
        .expect("start lock directory child");
    assert_child(child);
}

async fn prepare_project(root: &Path) {
    let data = root.join("parent-data");
    let installation = root.join("parent-installation");
    for directory in [&data, &installation] {
        fs::create_dir_all(directory).expect("parent directory");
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
    .expect("parent app");
    let project = root.join("project");
    fs::create_dir_all(&project).expect("project directory");
    app.handle()
        .create_semantic_project(NewSemanticProject::new(project, "project"))
        .await
        .expect("prepare semantic project");
    app.shutdown().await.expect("parent shutdown");
}

fn child(mode: &str, test: &str, root: &Path) -> Command {
    let test = format!("startup::{test}");
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command
        .args(["--exact", test.as_str(), "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_ROOT, root)
        .env_remove("OPENFLOW_LOG")
        .env_remove("OPENFLOW_DATA_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn assert_child(mut child: Child) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().expect("child status").is_none() {
        if Instant::now() >= deadline {
            child.kill().expect("stop hung child");
            child.wait().expect("reap hung child");
            panic!("startup child did not complete before deadline");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("read child results");
    assert!(
        output.status.success(),
        "startup child failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn child_root() -> PathBuf {
    PathBuf::from(std::env::var_os(CHILD_ROOT).expect("child root"))
}

fn directories(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let data = root.join("data");
    let installation = root.join("installation");
    let project = root.join("project");
    for directory in [&data, &installation, &project] {
        fs::create_dir_all(directory).expect("child directory");
    }
    (data, installation, project)
}

fn failing_logging(data: &Path) -> LogConfig {
    LogConfig::new(data.join("logs"), "test")
        .with_stderr(false)
        .with_events(LogEvents::new(&["Bad.name"]))
}

fn startup_file(root: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    let directory = root
        .join("home")
        .join("Library/Application Support")
        .join("Openflow Startup");
    #[cfg(target_os = "windows")]
    let directory = root.join("local").join("Openflow").join("startup");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let directory = root.join("state").join("openflow").join("startup");
    directory.join(STARTUP_FILE)
}

#[tokio::test]
async fn logging_child() {
    if std::env::var(CHILD_MODE).as_deref() != Ok("logging") {
        return;
    }
    let root = child_root();
    let (data, installation, project) = directories(&root);
    let mut app = App::start(
        AppConfig::new(data.clone(), installation, failing_logging(&data)),
        PlatformPorts::default(),
    )
    .await
    .expect("start without logging");
    let snapshot = app.handle().subscribe().0;
    assert!(
        snapshot
            .unavailable_capabilities()
            .iter()
            .any(|error| error.code().as_str() == "app.logging_unavailable")
    );
    let failure = fs::read_to_string(startup_file(&root)).expect("startup failure file");
    assert_eq!(failure.lines().count(), 5);
    assert!(failure.contains("version="));
    assert!(failure.contains("os="));
    assert!(failure.contains("arch="));
    assert!(failure.contains("failure=Invalid log events"));
    assert!(failure.contains("at="));
    assert!(!failure.contains(root.to_str().expect("UTF-8 root")));
    let summary = app
        .handle()
        .open_project(ProjectLocation::new(project))
        .await
        .expect("open project without logging");
    assert_eq!(summary.name(), "project");
    assert_eq!(
        app.shutdown().await.expect("shutdown without logging"),
        FlushOutcome::Degraded
    );
}

#[tokio::test]
async fn lock_child() {
    if std::env::var(CHILD_MODE).as_deref() != Ok("lock") {
        return;
    }
    let root = child_root();
    let (data, installation, project) = directories(&root);
    let mut app = App::start(
        AppConfig::new(data.clone(), installation, failing_logging(&data)),
        PlatformPorts::default(),
    )
    .await
    .expect("start without lock directory");
    let handle = app.handle();
    let snapshot = handle.subscribe().0;
    assert!(
        snapshot
            .unavailable_capabilities()
            .iter()
            .any(|error| error.code().as_str() == "app.lock_directory_unavailable")
    );
    let error = handle
        .open_project(ProjectLocation::new(project))
        .await
        .expect_err("open project without lock directory");
    assert_eq!(error.code().as_str(), "app.lock_directory_unavailable");
    assert!(
        handle
            .list_projects()
            .await
            .expect("list projects")
            .is_empty()
    );
    assert_eq!(
        app.shutdown()
            .await
            .expect("shutdown without lock directory"),
        FlushOutcome::Degraded
    );
}

#[tokio::test]
async fn remembered_project_reopens_only_when_restore_last_project_is_enabled() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "remembered").await;
    app.shutdown().await.expect("shutdown");
    drop(handle);
    drop(app);

    let (mut app, handle) = common::start_app(&temp).await;
    assert!(handle.subscribe().0.project().is_none());
    let settings = handle.settings().await.expect("settings");
    handle
        .update_settings(
            settings.revision().clone(),
            SettingsPatch::default().with_path(
                vec![
                    "settings".to_owned(),
                    "general".to_owned(),
                    "restoreLastProject".to_owned(),
                ],
                serde_json::Value::Bool(true),
            ),
        )
        .await
        .expect("enable restore last project");
    app.shutdown().await.expect("shutdown");
    drop(handle);
    drop(app);

    let (mut app, handle) = common::start_app(&temp).await;
    let snapshot = handle.subscribe().0;
    assert_eq!(
        snapshot
            .project()
            .expect("remembered project reopened")
            .directory(),
        directory
            .canonicalize()
            .expect("canonical project directory")
            .as_path()
    );
    app.shutdown().await.expect("shutdown");
}
