#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, AppError, AppHandle, CredentialKey, CredentialStore, NewProject, PlatformPorts,
    ProjectSummary, Secret, WorkspacePath,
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
    .with_user_directory(temp.path().join("user"))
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

pub fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}
