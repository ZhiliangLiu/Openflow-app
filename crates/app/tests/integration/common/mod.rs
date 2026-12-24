#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{
    App, AppConfig, AppError, AppHandle, CredentialKey, CredentialStore, NewSemanticProject,
    PlatformPorts, ProjectSummary, Secret, WorkspacePath,
};
use logging::LogConfig;

#[derive(Clone, Default)]
pub struct MemoryCredentials {
    values: Arc<Mutex<HashMap<String, String>>>,
    fail_sets: Arc<AtomicBool>,
}

impl MemoryCredentials {
    pub fn value(&self, key: &str) -> Option<String> {
        self.values.lock().expect("credentials").get(key).cloned()
    }

    pub fn contains_secret(&self, secret: &str) -> bool {
        self.values
            .lock()
            .expect("credentials")
            .values()
            .any(|value| value == secret)
    }

    pub fn fail_sets(&self) {
        self.fail_sets.store(true, Ordering::SeqCst);
    }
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
        if self.fail_sets.load(Ordering::SeqCst) {
            return Err(AppError::builder(app::ErrorCode::from_static(
                "app.credential_store_unavailable",
            ))
            .build());
        }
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

pub async fn wait_for_open_cleanup(handle: &AppHandle, expired: &Path) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while expired.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("opening a project removes expired entries in the background");
    handle
        .flush_project_edits()
        .await
        .expect("settle the opening cleanup");
}

pub async fn start_app(temp: &tempfile::TempDir) -> (App, AppHandle) {
    start_app_with_options(
        temp,
        Arc::new(MemoryCredentials::default()),
        None,
        PlatformPorts::default(),
    )
    .await
}

pub async fn start_app_with_ports(
    temp: &tempfile::TempDir,
    ports: PlatformPorts,
) -> (App, AppHandle) {
    start_app_with_options(temp, Arc::new(MemoryCredentials::default()), None, ports).await
}

pub async fn start_app_with_credentials(
    temp: &tempfile::TempDir,
    credentials: Arc<dyn CredentialStore>,
) -> (App, AppHandle) {
    start_app_with_options(temp, credentials, None, PlatformPorts::default()).await
}

pub async fn start_app_with_lock_directory(
    temp: &tempfile::TempDir,
    lock_directory: &Path,
) -> (App, AppHandle) {
    start_app_with_options(
        temp,
        Arc::new(MemoryCredentials::default()),
        Some(lock_directory.to_path_buf()),
        PlatformPorts::default(),
    )
    .await
}

async fn start_app_with_options(
    temp: &tempfile::TempDir,
    credentials: Arc<dyn CredentialStore>,
    lock_directory: Option<PathBuf>,
    ports: PlatformPorts,
) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::create_dir_all(&install).expect("install dir");
    let lock_directory = lock_directory.unwrap_or_else(|| temp.path().join("locks"));
    let config = AppConfig::new(
        data,
        install,
        LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
    )
    .with_user_directory(temp.path().join("user"))
    .with_lock_directory(lock_directory)
    .with_runtime(tokio::runtime::Handle::current())
    .with_credential_store(credentials);
    let app = App::start(config, ports).await.expect("start app");
    let handle = app.handle();
    (app, handle)
}

pub async fn start_app_at_data_directory(
    temp: &tempfile::TempDir,
    data_directory: PathBuf,
) -> (App, AppHandle) {
    let install = temp.path().join("install");
    let logs = temp.path().join("logs");
    std::fs::create_dir_all(&install).expect("install dir");
    std::fs::create_dir_all(&logs).expect("log dir");
    std::fs::create_dir_all(&data_directory).expect("data dir");
    let config = AppConfig::new(
        data_directory,
        install,
        LogConfig::new(logs, "0.1.0").with_stderr(false),
    )
    .with_user_directory(temp.path().join("user"))
    .with_lock_directory(temp.path().join("locks"))
    .with_runtime(tokio::runtime::Handle::current())
    .with_credential_store(Arc::new(MemoryCredentials::default()));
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
    create_semantic_project(handle, temp, name).await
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
    std::fs::read_to_string(directory.join("canvases/main/canvas.json")).expect("initial canvas")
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
