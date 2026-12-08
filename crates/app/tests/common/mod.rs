#![allow(dead_code)]

use std::path::PathBuf;

use app::{App, AppConfig, AppHandle, NewProject, PlatformPorts, ProjectSummary, WorkspacePath};
use logging::LogConfig;

pub async fn start_app(temp: &tempfile::TempDir) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::create_dir_all(&install).expect("install dir");
    let config = AppConfig::new(
        data,
        install,
        LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
    )
    .with_runtime(tokio::runtime::Handle::current());
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();
    (app, handle)
}

pub async fn create_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project dir");
    let summary = handle
        .create_project(NewProject::new(directory.clone()))
        .await
        .expect("create project");
    (summary, directory)
}

pub fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}
