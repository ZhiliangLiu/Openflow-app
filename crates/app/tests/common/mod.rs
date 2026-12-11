#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, AppError, AppHandle, CredentialKey, CredentialStore, NewProject,
    NewSemanticProject, PlatformPorts, ProjectSummary, Secret, WorkspacePath,
};
use logging::LogConfig;

#[derive(Clone, Default)]
pub struct MemoryCredentials {
    values: Arc<Mutex<HashMap<String, String>>>,
}

impl CredentialStore for MemoryCredentials {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
        Ok(self
            .values
            .lock()
            .expect("credentials")
            .get(key.as_str())
            .cloned()
            .map(Secret::new))
    }

    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
        self.values
            .lock()
            .expect("credentials")
            .insert(key.as_str().to_owned(), secret.expose().clone());
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), AppError> {
        self.values
            .lock()
            .expect("credentials")
            .remove(key.as_str());
        Ok(())
    }
}

pub async fn start_app(temp: &tempfile::TempDir) -> (App, AppHandle) {
    start_app_with_credentials(temp, Arc::new(MemoryCredentials::default())).await
}

pub async fn start_app_with_credentials(
    temp: &tempfile::TempDir,
    credentials: Arc<dyn CredentialStore>,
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

pub async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = empty_project_directory(temp, name);
    let summary = handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), name))
        .await
        .expect("create semantic project");
    (summary, directory)
}

pub fn empty_project_directory(temp: &tempfile::TempDir, name: &str) -> PathBuf {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project dir");
    directory
}

pub fn semantic_manifest_text(directory: &std::path::Path) -> String {
    std::fs::read_to_string(directory.join("openflow.toml")).expect("manifest")
}

pub fn semantic_initial_canvas_text(directory: &std::path::Path) -> String {
    std::fs::read_to_string(directory.join("canvases/main.json")).expect("initial canvas")
}

pub fn copy_project_directory(source: &std::path::Path, target: &std::path::Path) {
    std::fs::create_dir_all(target).expect("copy target");
    for entry in std::fs::read_dir(source).expect("copy source") {
        let entry = entry.expect("copy entry");
        let name = entry.file_name();
        let from = entry.path();
        let to = target.join(&name);
        if entry.file_type().expect("copy file type").is_dir() {
            copy_project_directory(&from, &to);
        } else {
            std::fs::copy(&from, &to).expect("copy file");
        }
    }
}

pub fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}
