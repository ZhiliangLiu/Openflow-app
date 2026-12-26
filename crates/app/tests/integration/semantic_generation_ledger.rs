#![cfg(feature = "test-support")]

use crate::common;

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app::{
    AdoptSemanticTake, App, AppConfig, AppEvent, AppEventDelivery, AppHandle, CreativeDefaults,
    FileRevision, GeneratedMedia, ImageRequest, LegacyMigrationAdoption,
    MediaRequest, MediaSelection, MediaSource, MediaType, NewSemanticProject, PlatformPorts,
    ProjectLocation, ProjectPatch, ProjectTransaction, ProviderBalance, ProviderDescriptor,
    ProviderModel, ProviderModelType, ProviderPrice, SymbolId, TaskId, TaskState, TaskType,
    TrashQuery, TrashReason, WorkspacePath,
};
use futures::future::BoxFuture;
use logging::LogConfig;
use providers::{
    MediaCancel, MediaPoll, MediaProviderPlugin, MediaSubmission,
    ModelParameterSchema, PluginContext, PriceRequest, ProviderError, ProviderTaskData,
};
use types::CancellationToken;

const PROVIDER: &str = "scripted-ledger";
const MODEL: &str = "image-1";
const NODE: &str = "hero";

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(value).expect("node"),
    )
}

enum GenerateAction {
    Complete(Vec<u8>),
    Accepted(String),
    Block(Arc<tokio::sync::Notify>),
}

enum ResumeAction {
    Complete(Vec<u8>),
    Block(Arc<tokio::sync::Notify>),
}

struct ScriptedLedgerProvider {
    descriptor: ProviderDescriptor,
    generate_actions: Mutex<VecDeque<GenerateAction>>,
    resume_actions: Mutex<VecDeque<ResumeAction>>,
    generate_calls: AtomicUsize,
    resume_calls: AtomicUsize,
    generate_entered: Arc<tokio::sync::Notify>,
    resume_entered: Arc<tokio::sync::Notify>,
}

impl ScriptedLedgerProvider {
    fn new() -> Self {
        let mut descriptor = ProviderDescriptor::new(PROVIDER, "Scripted ledger", "1");
        descriptor
            .models
            .push(ProviderModel::new(MODEL, "Image", ProviderModelType::Image));
        Self {
            descriptor,
            generate_actions: Mutex::new(VecDeque::new()),
            resume_actions: Mutex::new(VecDeque::new()),
            generate_calls: AtomicUsize::new(0),
            resume_calls: AtomicUsize::new(0),
            generate_entered: Arc::new(tokio::sync::Notify::new()),
            resume_entered: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn push_generate(&self, action: GenerateAction) {
        self.generate_actions
            .lock()
            .expect("generate actions")
            .push_back(action);
    }

    fn push_resume(&self, action: ResumeAction) {
        self.resume_actions
            .lock()
            .expect("resume actions")
            .push_back(action);
    }

    fn generate_calls(&self) -> usize {
        self.generate_calls.load(Ordering::SeqCst)
    }

    fn resume_calls(&self) -> usize {
        self.resume_calls.load(Ordering::SeqCst)
    }
}

fn generated(bytes: Vec<u8>) -> Vec<GeneratedMedia> {
    vec![GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Bytes(bytes),
        "image/png",
    )]
}

impl MediaProviderPlugin for ScriptedLedgerProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        if model_id == MODEL {
            Some(ModelParameterSchema::new(
                PROVIDER,
                MODEL,
                "scripted",
                MediaType::Image,
            ))
        } else {
            None
        }
    }

    fn adapter_identity(&self) -> &str {
        "scripted-ledger-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.generate_calls.fetch_add(1, Ordering::SeqCst);
        let action = self
            .generate_actions
            .lock()
            .expect("generate actions")
            .pop_front();
        let entered = Arc::clone(&self.generate_entered);
        Box::pin(async move {
            match action {
                Some(GenerateAction::Complete(bytes)) => {
                    Ok(MediaSubmission::Complete(generated(bytes)))
                }
                Some(GenerateAction::Accepted(remote_id)) => {
                    Ok(MediaSubmission::Accepted(ProviderTaskData::new(remote_id)))
                }
                Some(GenerateAction::Block(gate)) => {
                    entered.notify_one();
                    gate.notified().await;
                    Ok(MediaSubmission::Accepted(ProviderTaskData::new("late")))
                }
                None => Err(ProviderError::unsupported("no scripted generation")),
            }
        })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.resume_calls.fetch_add(1, Ordering::SeqCst);
        let action = self
            .resume_actions
            .lock()
            .expect("resume actions")
            .pop_front();
        let entered = Arc::clone(&self.resume_entered);
        Box::pin(async move {
            match action {
                Some(ResumeAction::Complete(bytes)) => Ok(MediaPoll::Complete(generated(bytes))),
                Some(ResumeAction::Block(gate)) => {
                    entered.notify_one();
                    gate.notified().await;
                    Ok(MediaPoll::Complete(generated(b"late result".to_vec())))
                }
                None => Err(ProviderError::unsupported("no scripted resume")),
            }
        })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async {
            Ok(ProviderBalance::new(
                0.0,
                "credits",
                providers::KeyBalance::Unlimited,
            ))
        })
    }
}

async fn start_app_with_provider(
    temp: &tempfile::TempDir,
    provider: Arc<ScriptedLedgerProvider>,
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
    .with_credential_store(Arc::new(common::MemoryCredentials::default()));
    let ports = PlatformPorts::default().with_semantic_media_provider(provider);
    let app = App::start(config, ports).await.expect("start app");
    let handle = app.handle();
    (app, handle)
}

async fn create_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (PathBuf, String) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (
        directory,
        summary.project_id().expect("project id").to_owned(),
    )
}

async fn write_node(handle: &AppHandle, node: &str, prompt: &str) {
    write_named_node(handle, node, node, prompt).await;
}

async fn write_named_node(handle: &AppHandle, node: &str, name: &str, prompt: &str) {
    let epoch = handle.project_epoch().expect("epoch");
    let xml = format!(
        "<image-gen id=\"{node}\" name=\"{name}\"><params provider=\"{PROVIDER}\" model=\"{MODEL}\" /><prompt>{prompt}</prompt></image-gen>"
    );
    let path = WorkspacePath::parse(&format!("canvases/main/nodes/{node}.xml")).expect("node path");
    let expected = handle
        .semantic_source_revision(&path)
        .expect("source revision lookup");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                xml.into_bytes(),
                expected,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write node");
}

async fn write_locked_node(handle: &AppHandle, node: &str) {
    let epoch = handle.project_epoch().expect("epoch");
    let xml = format!(
        "<image-gen id=\"{node}\" name=\"{node}\" locked=\"true\"><params provider=\"{PROVIDER}\" model=\"{MODEL}\" /><prompt>locked prompt</prompt></image-gen>"
    );
    let path = WorkspacePath::parse(&format!("canvases/main/nodes/{node}.xml")).expect("node path");
    let expected = handle
        .semantic_source_revision(&path)
        .expect("source revision lookup");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                xml.into_bytes(),
                expected,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write locked node");
}

async fn trash_page(handle: &AppHandle) -> app::TrashPage {
    handle
        .project_trash(TrashQuery::new())
        .expect("trash task")
        .result()
        .await
        .expect("trash page")
}

fn image_request() -> MediaRequest {
    MediaRequest::Image(ImageRequest::new(
        MediaSelection::new(PROVIDER, MODEL),
        "a painted hero",
    ))
}

fn task_path(directory: &Path, task: &TaskId) -> PathBuf {
    directory
        .join(".openflow/tasks")
        .join(format!("{}.json", task.as_str()))
}

async fn record_value(handle: &AppHandle, task: &TaskId) -> serde_json::Value {
    handle
        .semantic_generation_record_for_test(task)
        .await
        .expect("record read")
        .expect("record exists")
}

async fn write_record_value(handle: &AppHandle, task: &TaskId, value: serde_json::Value) {
    handle
        .semantic_generation_write_record_for_test(task, value)
        .await
        .expect("record write");
}

fn copy_project_directory(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("copy target");
    for entry in std::fs::read_dir(from).expect("read source") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_project_directory(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

fn now_milliseconds() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_millis(),
    )
    .expect("milliseconds fit")
}

async fn adopt_candidate(
    handle: &AppHandle,
    node: app::NodeKey,
    take: app::CandidateTakeId,
) -> app::TransactionReceipt {
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                take,
            ),
            CancellationToken::new(),
        )
        .await
        .expect("adopt candidate")
}

async fn candidate_takes(handle: &AppHandle, node: app::NodeKey) -> Vec<app::CandidateTake> {
    handle
        .semantic_candidate_takes(node)
        .expect("candidate task")
        .result()
        .await
        .expect("candidate takes")
}

fn candidate_path(record: &serde_json::Value) -> String {
    record["candidates"][0]["path"]
        .as_str()
        .expect("candidate path")
        .to_owned()
}

fn candidate_hash(record: &serde_json::Value) -> String {
    record["candidates"][0]["hash"]
        .as_str()
        .expect("candidate hash")
        .to_owned()
}

fn ambiguous_record(
    source: &serde_json::Value,
    task: &TaskId,
    node: &str,
    created_at_milliseconds: i64,
    error_code: &str,
    remote_id: Option<&str>,
) -> serde_json::Value {
    let mut record = source.clone();
    record["taskId"] = serde_json::Value::String(task.as_str().to_owned());
    record["node"] = serde_json::Value::String(node.to_owned());
    record["state"] = serde_json::Value::String("resultUnknown".to_owned());
    record["errorCode"] = serde_json::Value::String(error_code.to_owned());
    record["dismissed"] = serde_json::Value::Bool(false);
    record["createdAtMilliseconds"] = serde_json::json!(created_at_milliseconds);
    record["updatedAtMilliseconds"] = serde_json::json!(created_at_milliseconds);
    record["candidates"] = serde_json::json!([]);
    let checkpoint = match remote_id {
        Some(remote_id) => serde_json::json!({
            "version": 1,
            "providerId": PROVIDER,
            "adapterIdentity": "scripted-ledger-1",
            "connectionRevision": "revision",
            "stage": "accepted",
            "providerData": { "remoteId": remote_id }
        }),
        None => serde_json::json!({
            "version": 1,
            "providerId": PROVIDER,
            "adapterIdentity": "scripted-ledger-1",
            "connectionRevision": "revision",
            "stage": "prepared"
        }),
    };
    record["checkpoint"] = checkpoint;
    record
}

fn completed_record(
    source: &serde_json::Value,
    task: &TaskId,
    node: &str,
    state: &str,
    created_at_milliseconds: i64,
) -> serde_json::Value {
    let mut record = source.clone();
    record["taskId"] = serde_json::Value::String(task.as_str().to_owned());
    record["node"] = serde_json::Value::String(node.to_owned());
    record["state"] = serde_json::Value::String(state.to_owned());
    record["dismissed"] = serde_json::Value::Bool(false);
    record["errorCode"] = serde_json::Value::Null;
    record["createdAtMilliseconds"] = serde_json::json!(created_at_milliseconds);
    record["updatedAtMilliseconds"] = serde_json::json!(created_at_milliseconds);
    record["candidates"] = serde_json::json!([]);
    record
}

async fn reopen_project(handle: &AppHandle, directory: &Path) {
    handle.close_project().await.expect("close project");
    handle
        .open_project(ProjectLocation::new(directory.to_path_buf()))
        .await
        .expect("reopen project");
}

async fn baseline_record(
    handle: &AppHandle,
    provider: &Arc<ScriptedLedgerProvider>,
    task: &TaskId,
    bytes: &[u8],
) -> serde_json::Value {
    provider.push_generate(GenerateAction::Complete(bytes.to_vec()));
    handle
        .semantic_generation_execute_media_for_test(node_key(NODE), task.clone(), image_request())
        .await
        .expect("baseline generation");
    record_value(handle, task).await
}

async fn baseline_record_for_node(
    handle: &AppHandle,
    provider: &Arc<ScriptedLedgerProvider>,
    node: &str,
    task: &TaskId,
    bytes: &[u8],
) -> serde_json::Value {
    provider.push_generate(GenerateAction::Complete(bytes.to_vec()));
    handle
        .semantic_generation_execute_media_for_test(node_key(node), task.clone(), image_request())
        .await
        .expect("baseline generation");
    record_value(handle, task).await
}

#[tokio::test]
async fn take_ownership_is_bound_to_project_node_and_content() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"owner image one".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, original_project) = create_project(&handle, &temp, "owner").await;
    write_node(&handle, NODE, "first prompt").await;
    write_node(&handle, "hero-copy", "first prompt").await;
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(
            node_key(NODE),
            task.clone(),
            image_request(),
        )
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let epoch = handle.project_epoch().expect("epoch");
    let take_id = takes[0].id().clone();

    let wrong_node = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                epoch.clone(),
                node_key("hero-copy"),
                take_id.clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("take ownership is bound to its node");
    assert_eq!(wrong_node.code().as_str(), "app.task_not_resumable");

    let record = record_value(&handle, &task).await;
    let staged = candidate_path(&record);
    std::fs::write(directory.join(&staged), b"tampered bytes").expect("tamper candidate");
    let changed_content = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                epoch.clone(),
                node_key(NODE),
                take_id.clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("edited candidate content loses verification");
    assert_eq!(changed_content.code().as_str(), "app.conflict");
    std::fs::write(directory.join(&staged), b"owner image one").expect("restore candidate");

    let mut forged = record.clone();
    forged["candidates"][0]["path"] = serde_json::Value::String("media/outputs/forged.png".into());
    std::fs::write(
        task_path(&directory, &task),
        serde_json::to_vec_pretty(&forged).expect("forged record"),
    )
    .expect("write forged record");
    assert!(
        handle
            .semantic_candidate_takes(node_key(NODE))
            .expect("candidate task")
            .result()
            .await
            .expect("candidates")
            .is_empty()
    );
    std::fs::write(
        task_path(&directory, &task),
        serde_json::to_vec_pretty(&record).expect("record"),
    )
    .expect("restore record");

    handle.close_project().await.expect("close owner");
    let copy_directory = temp.path().join("owner-copy");
    copy_project_directory(&directory, &copy_directory);
    let moved = temp.path().join("owner-moved");
    std::fs::rename(&directory, &moved).expect("move project");
    handle
        .relocate_semantic_project(&directory, ProjectLocation::new(moved.clone()))
        .await
        .expect("open relocated project");
    let relocated = handle
        .semantic_candidate_takes(node_key(NODE))
        .expect("candidate task")
        .result()
        .await
        .expect("relocated candidates");
    assert_eq!(relocated.len(), 1);
    let receipt = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key(NODE),
                take_id.clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("relocated adoption");
    assert!(
        receipt
            .paths()
            .iter()
            .any(|path| path.as_str().contains("canvases/main/results/hero"))
    );
    let result_text = std::fs::read_to_string(moved.join("canvases/main/results/hero.json")).expect("result");
    assert!(result_text.contains("\"node\": \"hero\""));

    handle.close_project().await.expect("close relocated");
    let copied = handle
        .open_semantic_project_as_copy(ProjectLocation::new(copy_directory))
        .await
        .expect("open copy");
    assert_ne!(
        copied.project_id().expect("copy id"),
        original_project.as_str()
    );
    assert!(
        handle
            .semantic_candidate_takes(node_key(NODE))
            .expect("candidate task")
            .result()
            .await
            .expect("copy candidates")
            .is_empty()
    );
    let copied_adoption = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key(NODE),
                take_id
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("a copy never inherits take ownership");
    assert_eq!(copied_adoption.code().as_str(), "app.task_not_resumable");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn candidate_arrival_is_durable_and_never_changes_results() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let gate = Arc::new(tokio::sync::Notify::new());
    provider.push_generate(GenerateAction::Accepted("remote-durable".to_owned()));
    provider.push_resume(ResumeAction::Block(Arc::clone(&gate)));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "durable").await;
    write_node(&handle, NODE, "durable prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();

    let execute = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(10), provider.resume_entered.notified())
        .await
        .expect("provider accepted the paid submission");
    assert!(!directory.join("canvases/main/results/hero.json").exists());
    assert!(
        handle
            .semantic_candidate_takes(node.clone())
            .expect("candidate task")
            .result()
            .await
            .expect("candidates")
            .is_empty()
    );
    let accepted = record_value(&handle, &task).await;
    assert_eq!(accepted["state"], "running");
    assert_eq!(accepted["checkpoint"]["stage"], "accepted");
    gate.notify_one();
    let takes = execute.await.expect("execute task").expect("execution");
    assert_eq!(takes.len(), 1);
    assert!(!directory.join("canvases/main/results/hero.json").exists());
    let ready = record_value(&handle, &task).await;
    assert_eq!(ready["state"], "ready");
    assert_eq!(ready["provider"]["providerId"], PROVIDER);
    assert_eq!(ready["model"], MODEL);
    assert_eq!(ready["request"]["compiledText"], "a painted hero");
    assert_eq!(ready["request"]["parameters"]["provider"], PROVIDER);
    assert!(
        ready["fingerprint"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    assert!(
        ready["candidates"][0]["path"]
            .as_str()
            .is_some_and(|path| path.starts_with(".openflow/trash/files/"))
    );
    let pending = trash_page(&handle).await;
    assert!(pending.is_empty());
    assert_eq!(
        handle
            .semantic_candidate_takes(node.clone())
            .expect("candidate task")
            .result()
            .await
            .expect("candidates")
            .len(),
        1
    );
    let mut expired = record_value(&handle, &task).await;
    expired["candidates"][0]["expiresAtMilliseconds"] = serde_json::json!(1);
    write_record_value(&handle, &task, expired).await;
    assert!(
        handle
            .semantic_candidate_takes(node.clone())
            .expect("candidate task")
            .result()
            .await
            .expect("expired candidates")
            .is_empty()
    );
    let purged = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("expired take is unavailable");
    assert_eq!(purged.code().as_str(), "project_model.media_purged");
    write_record_value(&handle, &task, ready).await;

    let receipt = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("adopt candidate");
    let result_path = WorkspacePath::parse("canvases/main/results/hero.json").expect("result path");
    assert!(receipt.paths().contains(&result_path));
    assert!(directory.join("canvases/main/results/hero.json").is_file());
    let adopted = std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("result");
    assert!(adopted.contains("media/outputs/hero-"));
    let adopted_source = adopted
        .split('"')
        .collect::<Vec<_>>()
        .into_iter()
        .find(|part| part.starts_with("media/outputs/hero-"))
        .expect("adopted source");
    assert!(directory.join(adopted_source).is_file());
    assert!(trash_page(&handle).await.is_empty());

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(!directory.join("canvases/main/results/hero.json").exists());
    assert!(!directory.join(adopted_source).exists());
    assert_eq!(
        handle
            .semantic_candidate_takes(node.clone())
            .expect("candidate task")
            .result()
            .await
            .expect("candidates after undo")
            .len(),
        1
    );
    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    assert!(directory.join("canvases/main/results/hero.json").is_file());

    let mut stale_adopted = record_value(&handle, &task).await;
    assert_eq!(stale_adopted["candidates"][0]["adopted"].as_bool(), Some(true));
    assert_eq!(
        stale_adopted["candidates"][0]["path"].as_str(),
        Some(adopted_source)
    );
    stale_adopted["candidates"][0]["expiresAtMilliseconds"] = serde_json::json!(1);
    write_record_value(&handle, &task, stale_adopted).await;
    let adopted_candidates = handle
        .semantic_candidate_takes(node.clone())
        .expect("candidate task")
        .result()
        .await
        .expect("adopted candidates");
    assert_eq!(adopted_candidates.len(), 1);
    assert!(adopted_candidates[0].is_adopted());
    assert_eq!(adopted_candidates[0].media_path(), Some(adopted_source));
    assert_eq!(
        adopted_candidates[0].trash_expires_at_milliseconds(),
        None
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn concurrent_run_and_restart_never_submit_a_paid_attempt_twice() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"single paid image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "concurrent").await;
    write_node(&handle, NODE, "concurrent prompt").await;
    let node = node_key(NODE);

    let task = TaskId::new();
    let first = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("first submission");
    let second = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("repeated delivery is idempotent");
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(first, second);

    let raced_task = TaskId::new();
    provider.push_generate(GenerateAction::Complete(b"raced paid image".to_vec()));
    let before_race = provider.generate_calls();
    let left = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = raced_task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    let right = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = raced_task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    let left = left.await.expect("left join");
    let right = right.await.expect("right join");
    assert!(left.is_ok() || right.is_ok());
    assert_eq!(provider.generate_calls(), before_race + 1);

    let blocked_task = TaskId::new();
    let blocked_path = task_path(&directory, &blocked_task);
    std::fs::create_dir_all(&blocked_path).expect("block fence path");
    let before_block = provider.generate_calls();
    let not_submitted = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            blocked_task.clone(),
            image_request(),
        )
        .await
        .expect_err("a failed fence grants no submission");
    assert_eq!(not_submitted.code().as_str(), "providers.not_submitted");
    assert_eq!(provider.generate_calls(), before_block);
    std::fs::remove_dir(&blocked_path).expect("remove fence blocker");
    provider.push_generate(GenerateAction::Complete(b"after fence retry".to_vec()));
    handle
        .semantic_generation_execute_media_for_test(node.clone(), blocked_task, image_request())
        .await
        .expect("fresh authorization after a definite failure");

    let fenced_task = TaskId::new();
    let fence = Arc::new(tokio::sync::Notify::new());
    provider.push_generate(GenerateAction::Block(Arc::clone(&fence)));
    let before_fenced = provider.generate_calls();
    let in_flight = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = fenced_task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    tokio::time::timeout(
        Duration::from_secs(10),
        provider.generate_entered.notified(),
    )
    .await
    .expect("submission fence written before the provider call");
    in_flight.abort();
    if let Err(error) = in_flight.await {
        assert!(error.is_cancelled());
    }
    assert_eq!(provider.generate_calls(), before_fenced + 1);
    let fenced_record = record_value(&handle, &fenced_task).await;
    assert!(fenced_record["fence"].is_object());
    assert!(matches!(
        fenced_record["state"].as_str(),
        Some("fenced") | Some("running")
    ));
    let ambiguous = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            fenced_task.clone(),
            image_request(),
        )
        .await
        .expect_err("fenced attempt stays ambiguous");
    assert_eq!(ambiguous.code().as_str(), "providers.result_unknown");
    assert_eq!(provider.generate_calls(), before_fenced + 1);

    let accepted_task = TaskId::new();
    let poll_gate = Arc::new(tokio::sync::Notify::new());
    provider.push_generate(GenerateAction::Accepted("remote-accepted".to_owned()));
    provider.push_resume(ResumeAction::Block(Arc::clone(&poll_gate)));
    let before_accepted = provider.generate_calls();
    let accepted = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = accepted_task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(10), provider.resume_entered.notified())
        .await
        .expect("provider accepted the paid submission");
    accepted.abort();
    if let Err(error) = accepted.await {
        assert!(error.is_cancelled());
    }
    assert_eq!(provider.generate_calls(), before_accepted + 1);
    let accepted_record = record_value(&handle, &accepted_task).await;
    assert_eq!(accepted_record["checkpoint"]["stage"], "accepted");
    let refused = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            accepted_task.clone(),
            image_request(),
        )
        .await
        .expect_err("an accepted attempt is never resubmitted");
    assert_eq!(refused.code().as_str(), "providers.result_unknown");
    assert_eq!(provider.generate_calls(), before_accepted + 1);

    provider.push_resume(ResumeAction::Complete(b"recovered result".to_vec()));
    let resume_calls_before = provider.resume_calls();
    let recovered = handle
        .resume_semantic_generation(accepted_task.clone())
        .expect("resume task")
        .result()
        .await
        .expect("resume by remote polling");
    assert_eq!(recovered.len(), 1);
    assert_eq!(provider.generate_calls(), before_accepted + 1);
    assert_eq!(provider.resume_calls(), resume_calls_before + 1);
    let repeated = handle
        .resume_semantic_generation(accepted_task)
        .expect("resume task")
        .result()
        .await
        .expect("candidate delivery is idempotent");
    assert_eq!(repeated, recovered);
    assert_eq!(provider.resume_calls(), resume_calls_before + 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn reopening_a_project_reports_interrupted_attempts_as_unknown() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "interrupted").await;
    write_node(&handle, NODE, "interrupted prompt").await;
    let node = node_key(NODE);

    let task = TaskId::new();
    let gate = Arc::new(tokio::sync::Notify::new());
    provider.push_generate(GenerateAction::Block(Arc::clone(&gate)));
    let in_flight = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    tokio::time::timeout(
        Duration::from_secs(10),
        provider.generate_entered.notified(),
    )
    .await
    .expect("provider submission started");
    in_flight.abort();
    if let Err(error) = in_flight.await {
        assert!(error.is_cancelled());
    }
    let record = record_value(&handle, &task).await;
    assert!(
        matches!(
            record["state"].as_str(),
            Some("pending") | Some("running") | Some("fenced")
        ),
        "interrupted record state: {:?}",
        record["state"]
    );

    handle.close_project().await.expect("close project");
    assert!(handle.task(&task).is_none());
    handle
        .open_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");

    let recovered = handle.task(&task).expect("recovered task snapshot");
    let TaskState::ResultUnknown(error) = recovered.state() else {
        panic!("interrupted attempt must recover as result unknown");
    };
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    assert_eq!(recovered.task_type(), TaskType::ImageGeneration);
    assert_eq!(recovered.name(), "hero");
    assert_eq!(
        recovered.source().project_id(),
        handle.open_project_id(),
        "recovered snapshot belongs to the reopened project"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn recovery_reclassifies_pre_acceptance_rejections_as_failed() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "reclassify").await;
    write_node(&handle, NODE, "rate limited prompt").await;
    let baseline_task = TaskId::new();
    let baseline =
        baseline_record(&handle, &provider, &baseline_task, b"baseline rejection image").await;
    let rejected_task = TaskId::new();
    let rejected = ambiguous_record(
        &baseline,
        &rejected_task,
        NODE,
        now_milliseconds(),
        "providers.rate_limited",
        None,
    );
    write_record_value(&handle, &rejected_task, rejected).await;
    reopen_project(&handle, &directory).await;
    assert!(
        handle.task(&rejected_task).is_none(),
        "reclassified record must not surface"
    );
    let stored = record_value(&handle, &rejected_task).await;
    assert_eq!(stored["state"], "failed");
    assert_eq!(stored["errorCode"], "providers.rate_limited");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn recovery_surfaces_accepted_remote_records_with_generation_identity() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "identity").await;
    write_named_node(&handle, NODE, "Hero shot", "hero prompt").await;
    let baseline_task = TaskId::new();
    let baseline =
        baseline_record(&handle, &provider, &baseline_task, b"accepted identity image").await;
    let accepted_task = TaskId::new();
    let accepted = ambiguous_record(
        &baseline,
        &accepted_task,
        NODE,
        now_milliseconds().saturating_add(10),
        "providers.result_unknown",
        Some("job-42"),
    );
    write_record_value(&handle, &accepted_task, accepted).await;
    let unaccepted_task = TaskId::new();
    let unaccepted = ambiguous_record(
        &baseline,
        &unaccepted_task,
        NODE,
        now_milliseconds().saturating_add(20),
        "providers.result_unknown",
        None,
    );
    write_record_value(&handle, &unaccepted_task, unaccepted).await;
    let accepted_rejection_task = TaskId::new();
    let accepted_rejection = ambiguous_record(
        &baseline,
        &accepted_rejection_task,
        NODE,
        now_milliseconds().saturating_add(30),
        "providers.rate_limited",
        Some("job-rate-limited"),
    );
    write_record_value(&handle, &accepted_rejection_task, accepted_rejection).await;
    reopen_project(&handle, &directory).await;

    let snapshot = handle.task(&accepted_task).expect("accepted snapshot");
    let TaskState::ResultUnknown(error) = snapshot.state() else {
        panic!("accepted record must surface as result unknown");
    };
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    assert!(matches!(
        error.params().get("remote_id"),
        Some(app::ParamValue::Text(value)) if value.as_str() == "job-42"
    ));
    assert_eq!(snapshot.task_type(), TaskType::ImageGeneration);
    assert_eq!(snapshot.name(), "Hero shot");
    assert_eq!(
        snapshot.source().node().map(|node| node.as_str()),
        Some(NODE)
    );
    assert_eq!(snapshot.source().node_label(), Some("Hero shot"));
    assert_eq!(snapshot.source().project_id(), handle.open_project_id());

    let unaccepted_snapshot = handle.task(&unaccepted_task).expect("unaccepted snapshot");
    let TaskState::ResultUnknown(unaccepted_error) = unaccepted_snapshot.state() else {
        panic!("unaccepted record must surface as result unknown");
    };
    assert!(unaccepted_error.params().get("remote_id").is_none());
    assert_eq!(unaccepted_snapshot.task_type(), TaskType::ImageGeneration);

    let accepted_rejection_snapshot = handle
        .task(&accepted_rejection_task)
        .expect("accepted rejection stays under review");
    let TaskState::ResultUnknown(accepted_rejection_error) = accepted_rejection_snapshot.state()
    else {
        panic!("accepted rejection must stay under review");
    };
    assert!(matches!(
        accepted_rejection_error.params().get("remote_id"),
        Some(app::ParamValue::Text(value)) if value.as_str() == "job-rate-limited"
    ));
    let stored = record_value(&handle, &accepted_rejection_task).await;
    assert_eq!(stored["state"], "resultUnknown");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn recovery_dismisses_records_superseded_by_newer_ready_or_adopted_records() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "superseded-recovery").await;
    write_node(&handle, NODE, "superseded prompt").await;
    let baseline_task = TaskId::new();
    let baseline =
        baseline_record(&handle, &provider, &baseline_task, b"superseded baseline").await;
    std::fs::remove_file(task_path(&directory, &baseline_task)).expect("remove baseline record");
    let now = now_milliseconds();
    let stale_task = TaskId::new();
    let stale = ambiguous_record(
        &baseline,
        &stale_task,
        NODE,
        now.saturating_sub(10_000),
        "providers.result_unknown",
        None,
    );
    write_record_value(&handle, &stale_task, stale).await;
    let adopted_task = TaskId::new();
    let adopted = completed_record(&baseline, &adopted_task, NODE, "adopted", now);
    write_record_value(&handle, &adopted_task, adopted).await;
    reopen_project(&handle, &directory).await;

    assert!(handle.task(&stale_task).is_none());
    let stored = record_value(&handle, &stale_task).await;
    assert_eq!(stored["dismissed"], true);
    assert_eq!(stored["state"], "resultUnknown");
    assert!(handle.task(&adopted_task).is_none());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn in_session_ready_dismisses_older_ambiguous_records_and_removes_their_tasks() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "superseded-session").await;
    write_node(&handle, NODE, "in session prompt").await;
    write_node(&handle, "other", "other prompt").await;
    let baseline_task = TaskId::new();
    let baseline = baseline_record_for_node(
        &handle,
        &provider,
        "other",
        &baseline_task,
        b"other node baseline",
    )
    .await;
    let stale_task = TaskId::new();
    let stale = ambiguous_record(
        &baseline,
        &stale_task,
        NODE,
        now_milliseconds().saturating_sub(10_000),
        "providers.result_unknown",
        Some("job-old"),
    );
    write_record_value(&handle, &stale_task, stale).await;
    reopen_project(&handle, &directory).await;
    assert!(handle.task(&stale_task).is_some());

    let ready_task = TaskId::new();
    provider.push_generate(GenerateAction::Complete(b"fresh image".to_vec()));
    let takes = handle
        .semantic_generation_execute_media_for_test(
            node_key(NODE),
            ready_task.clone(),
            image_request(),
        )
        .await
        .expect("new generation becomes ready");
    assert_eq!(takes.len(), 1);
    assert!(handle.task(&stale_task).is_none());
    let stale_stored = record_value(&handle, &stale_task).await;
    assert_eq!(stale_stored["dismissed"], true);
    let ready_stored = record_value(&handle, &ready_task).await;
    assert_eq!(ready_stored["state"], "ready");
    assert_ne!(ready_stored["dismissed"], true);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn in_session_adoption_dismisses_older_ambiguous_records() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (_, _) = create_project(&handle, &temp, "superseded-adoption").await;
    write_node(&handle, NODE, "adoption prompt").await;
    let baseline_task = TaskId::new();
    let baseline =
        baseline_record(&handle, &provider, &baseline_task, b"adoption baseline").await;
    let ready_task = TaskId::new();
    provider.push_generate(GenerateAction::Complete(b"adoption candidate".to_vec()));
    let takes = handle
        .semantic_generation_execute_media_for_test(
            node_key(NODE),
            ready_task.clone(),
            image_request(),
        )
        .await
        .expect("new generation becomes ready");
    let ready_record = record_value(&handle, &ready_task).await;
    let created_at = ready_record["createdAtMilliseconds"]
        .as_i64()
        .expect("created time");
    let stale_task = TaskId::new();
    let stale = ambiguous_record(
        &baseline,
        &stale_task,
        NODE,
        created_at.saturating_sub(1),
        "providers.result_unknown",
        None,
    );
    write_record_value(&handle, &stale_task, stale).await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(epoch, node_key(NODE), takes[0].id().clone()),
            CancellationToken::new(),
        )
        .await
        .expect("adopt fresh candidate");
    let stored = record_value(&handle, &stale_task).await;
    assert_eq!(stored["dismissed"], true);
    let adopted = record_value(&handle, &ready_task).await;
    assert_eq!(adopted["state"], "adopted");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn dismissing_a_review_task_persists_and_is_validated() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "dismiss").await;
    write_node(&handle, NODE, "dismiss prompt").await;
    let baseline_task = TaskId::new();
    let baseline =
        baseline_record(&handle, &provider, &baseline_task, b"dismiss baseline").await;
    let task = TaskId::new();
    let accepted = ambiguous_record(
        &baseline,
        &task,
        NODE,
        now_milliseconds().saturating_add(10),
        "providers.result_unknown",
        Some("job-dismiss"),
    );
    write_record_value(&handle, &task, accepted).await;
    reopen_project(&handle, &directory).await;
    assert!(handle.task(&task).is_some());

    handle
        .dismiss_generation_task(task.clone())
        .await
        .expect("dismiss review task");
    assert!(handle.task(&task).is_none());
    let stored = record_value(&handle, &task).await;
    assert_eq!(stored["dismissed"], true);

    reopen_project(&handle, &directory).await;
    assert!(handle.task(&task).is_none());
    let stored = record_value(&handle, &task).await;
    assert_eq!(stored["dismissed"], true);

    let unknown = handle
        .dismiss_generation_task(TaskId::new())
        .await
        .expect_err("unknown task");
    assert_eq!(unknown.code().as_str(), "app.not_found");
    let completed = handle
        .dismiss_generation_task(baseline_task)
        .await
        .expect_err("completed record is not ambiguous");
    assert_eq!(completed.code().as_str(), "app.task_not_resumable");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_changed_provider_identity_refuses_delivery_without_resubmitting() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"paid image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (_, _) = create_project(&handle, &temp, "identity").await;
    write_node(&handle, NODE, "identity prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("delivery");
    let mut record = record_value(&handle, &task).await;
    let generate_calls = provider.generate_calls();
    record["provider"]["connectionRevision"] = serde_json::Value::String("changed".to_owned());
    write_record_value(&handle, &task, record).await;

    let error = handle
        .semantic_generation_execute_media_for_test(node, task, image_request())
        .await
        .expect_err("changed identity is not resubmitted");
    assert_eq!(error.code().as_str(), "app.task_not_resumable");
    assert_eq!(provider.generate_calls(), generate_calls);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_rejects_external_output_owner_conflict_and_switches_takes() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"baseline image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "baseline").await;
    write_node(&handle, NODE, "baseline prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take = takes[0].id().clone();
    let epoch = handle.project_epoch().expect("epoch");

    let record = record_value(&handle, &task).await;
    let hash = candidate_hash(&record);
    let target = format!("media/outputs/{NODE}-{}.png", &hash[..12]);
    let other_path = WorkspacePath::parse("canvases/main/results/other.json").expect("other path");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                other_path.clone(),
                format!(
                    "{{\n  \"version\": 2,\n  \"node\": \"other\",\n  \"src\": \"{target}\"\n}}\n"
                )
                .into_bytes(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("external output record");
    let conflict = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(epoch.clone(), node.clone(), take.clone()),
            CancellationToken::new(),
        )
        .await
        .expect_err("another owner of the output path conflicts");
    assert_eq!(
        conflict.code().as_str(),
        "project_model.output_owner_conflict"
    );
    assert!(!directory.join(&target).exists());
    assert!(!directory.join("canvases/main/results/hero.json").exists());
    let other_bytes = std::fs::read(directory.join("canvases/main/results/other.json")).expect("other record");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::delete(
                other_path,
                app::FileRevision::from_bytes(&other_bytes),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("remove external output record");

    let confirmed = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(epoch.clone(), node.clone(), take.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("adoption succeeds after removing the conflict");
    assert!(
        confirmed
            .paths()
            .iter()
            .any(|path| path.as_str() == "canvases/main/results/hero.json")
    );
    let first_source =
        std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("first adoption");
    let first_source = first_source
        .split('"')
        .find(|part| part.starts_with("media/outputs/hero-"))
        .expect("first source")
        .to_owned();
    assert!(directory.join(&first_source).is_file());

    handle
        .checkpoint_project("adopted baseline".to_owned())
        .expect("checkpoint task")
        .result()
        .await
        .expect("checkpoint")
        .expect("commit");

    provider.push_generate(GenerateAction::Complete(b"second baseline image".to_vec()));
    let second_task = TaskId::new();
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), second_task, image_request())
        .await
        .expect("second execute");
    assert_ne!(second_takes[0].id(), &take);
    let second = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                epoch.clone(),
                node.clone(),
                second_takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("second adoption");
    assert!(
        second
            .paths()
            .iter()
            .any(|path| path.as_str() == "canvases/main/results/hero.json")
    );
    let second_text =
        std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("second adoption");
    assert_ne!(
        second_text
            .split('"')
            .find(|part| part.starts_with("media/outputs/hero-")),
        Some(first_source.as_str())
    );
    assert!(
        directory.join(&first_source).is_file(),
        "HEAD-referenced media stays in place"
    );

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let undone = std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("undone");
    assert!(undone.contains(&first_source));
    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    let redone = std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("redone");
    assert!(redone.contains("media/outputs/hero-"));
    app.shutdown().await.expect("shutdown");
}

fn adopted_media_source(contents: &str) -> String {
    contents
        .split('"')
        .find(|part| part.starts_with("media/outputs/"))
        .expect("adopted media source")
        .to_owned()
}

#[tokio::test]
async fn uncommitted_superseded_output_enters_trash_and_undo_restores_it() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"first take".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"second take".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "superseded").await;
    write_node(&handle, NODE, "superseded prompt").await;
    let node = node_key(NODE);
    let epoch = handle.project_epoch().expect("epoch");

    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                epoch.clone(),
                node.clone(),
                first_takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("first adoption");
    let first_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("first result"),
    );
    assert!(directory.join(&first_source).is_file());

    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    let (_snapshot, mut events) = handle.subscribe();
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                epoch.clone(),
                node.clone(),
                second_takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("second adoption");
    let event_candidates = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match events.next().await {
                Some(AppEventDelivery::Event {
                    event:
                        AppEvent::SemanticCandidatesChanged {
                            candidates, ..
                        },
                    ..
                }) => break candidates,
                Some(AppEventDelivery::Event { .. }) => {}
                Some(_) | None => break Vec::new(),
            }
        }
    })
    .await
    .expect("candidate event");
    assert_eq!(event_candidates.len(), 2);
    let second_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("second result"),
    );
    assert_ne!(first_source, second_source);
    assert!(!directory.join(&first_source).exists());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].reason(), TrashReason::TakeSuperseded);
    assert_eq!(page.entries()[0].original_path().as_str(), first_source);
    let takes = handle
        .semantic_candidate_takes(node.clone())
        .expect("candidate task")
        .result()
        .await
        .expect("candidates after superseding");
    assert_eq!(takes.len(), 2);
    let superseded = takes
        .iter()
        .find(|take| take.id() == first_takes[0].id())
        .expect("superseded candidate");
    assert!(!superseded.is_adopted());
    let superseded_path = superseded
        .media_path()
        .expect("superseded media path");
    assert!(superseded_path.starts_with(".openflow/trash/files/"));
    assert!(directory.join(superseded_path).is_file());
    assert!(superseded.trash_expires_at_milliseconds().is_some());

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(directory.join(&first_source).is_file());
    assert!(!directory.join(&second_source).exists());
    assert!(
        std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("undone result")
            .contains(&first_source)
    );
    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    assert!(!directory.join(&first_source).exists());
    assert!(directory.join(&second_source).is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adopting_another_take_demotes_the_previous_media_take_and_can_switch_back() {
    const FIRST: &[u8] = b"first switch take";
    const SECOND: &[u8] = b"second switch take";
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(FIRST.to_vec()));
    provider.push_generate(GenerateAction::Complete(SECOND.to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "switch-media").await;
    write_node(&handle, NODE, "switch prompt").await;
    let node = node_key(NODE);

    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let first_task = first_takes[0].id().task().clone();
    let mut first_record = record_value(&handle, &first_task).await;
    first_record["candidates"][0]["expiresAtMilliseconds"] = serde_json::json!(1);
    write_record_value(&handle, &first_task, first_record).await;

    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    let before_second_adoption = now_milliseconds();
    adopt_candidate(&handle, node.clone(), second_takes[0].id().clone()).await;

    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 2);
    let adopted = takes
        .iter()
        .filter(|take| take.is_adopted())
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].id(), second_takes[0].id());
    let first = takes
        .iter()
        .find(|take| take.id() == first_takes[0].id())
        .expect("first take");
    assert!(!first.is_adopted());
    let demoted_expiry = first
        .trash_expires_at_milliseconds()
        .expect("demoted take has a trash expiry");
    let expected_expiry = before_second_adoption + 7 * 24 * 60 * 60 * 1000;
    assert!((demoted_expiry - expected_expiry).abs() < 60_000);
    let demoted_path = first.media_path().expect("demoted media path");
    assert!(demoted_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(demoted_path)).expect("demoted media"),
        FIRST.to_vec()
    );
    let first_candidate = format!("{}:0", first_task.as_str());
    let page = trash_page(&handle).await;
    assert!(page.entries().iter().any(|entry| {
        entry.reason() == TrashReason::TakeSuperseded
            && entry.candidate() == Some(first_candidate.as_str())
    }));

    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 2);
    let adopted = takes
        .iter()
        .filter(|take| take.is_adopted())
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].id(), first_takes[0].id());
    assert_eq!(
        std::fs::read(
            directory.join(adopted[0].media_path().expect("first adopted media path"))
        )
        .expect("first adopted media"),
        FIRST.to_vec()
    );
    let second = takes
        .iter()
        .find(|take| take.id() == second_takes[0].id())
        .expect("second take");
    assert!(!second.is_adopted());
    assert!(second.trash_expires_at_milliseconds().is_some());
    let second_path = second.media_path().expect("second media path");
    assert!(second_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(second_path)).expect("second demoted media"),
        SECOND.to_vec()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn switching_takes_rejects_a_tampered_active_adopted_output() {
    const FIRST: &[u8] = b"first verified take";
    const THIRD: &[u8] = b"third verified take";
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(FIRST.to_vec()));
    provider.push_generate(GenerateAction::Complete(THIRD.to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "verify-switch").await;
    write_node(&handle, NODE, "verify switch prompt").await;
    let node = node_key(NODE);

    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    let third_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("third take");
    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let first_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("first result"),
    );
    std::fs::write(directory.join(&first_source), b"tampered adopted output")
        .expect("tamper adopted output");
    let stale = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                third_takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("a tampered adopted output rejects the switch");
    assert_eq!(stale.code().as_str(), "project_model.revision_conflict");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn re_adopting_a_take_after_undoing_a_switch_restores_its_record() {
    const FIRST: &[u8] = b"first undone take";
    const SECOND: &[u8] = b"second undone take";
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(FIRST.to_vec()));
    provider.push_generate(GenerateAction::Complete(SECOND.to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "undo-switch").await;
    write_node(&handle, NODE, "undo switch prompt").await;
    let node = node_key(NODE);
    let result_path = directory.join("canvases/main/results/hero.json");
    let adopted_bytes = || {
        let source =
            adopted_media_source(&std::fs::read_to_string(&result_path).expect("result record"));
        std::fs::read(directory.join(source)).expect("adopted media")
    };

    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    let second_task = second_takes[0].id().task().clone();
    adopt_candidate(&handle, node.clone(), second_takes[0].id().clone()).await;
    assert_eq!(adopted_bytes(), SECOND);
    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(adopted_bytes(), FIRST);

    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    assert_eq!(adopted_bytes(), FIRST);
    let second_record = record_value(&handle, &second_task).await;
    assert_eq!(
        second_record["candidates"][0]["adopted"].as_bool(),
        Some(false)
    );

    adopt_candidate(&handle, node.clone(), second_takes[0].id().clone()).await;
    assert_eq!(adopted_bytes(), SECOND);
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 2);
    let adopted = takes
        .iter()
        .filter(|take| take.is_adopted())
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].id(), second_takes[0].id());
    let first = takes
        .iter()
        .find(|take| take.id() == first_takes[0].id())
        .expect("first take");
    assert!(!first.is_adopted());
    assert!(first.trash_expires_at_milliseconds().is_some());
    let first_path = first.media_path().expect("first media path");
    assert!(first_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(first_path)).expect("preserved first take"),
        FIRST
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_stale_adopted_media_take_recovers_after_switch() {
    const FIRST: &[u8] = b"legacy first take";
    const SECOND: &[u8] = b"legacy second take";
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(FIRST.to_vec()));
    provider.push_generate(GenerateAction::Complete(SECOND.to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "legacy-switch").await;
    write_node(&handle, NODE, "legacy switch prompt").await;
    let node = node_key(NODE);

    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let first_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("first result"),
    );
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    adopt_candidate(&handle, node.clone(), second_takes[0].id().clone()).await;
    let second_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("second result"),
    );
    assert_ne!(first_source, second_source);
    assert!(!directory.join(&first_source).exists());
    let first_task = first_takes[0].id().task().clone();
    let mut legacy_first = record_value(&handle, &first_task).await;
    legacy_first["candidates"][0]["adopted"] = serde_json::json!(true);
    legacy_first["candidates"][0]["path"] = serde_json::Value::String(first_source.clone());
    legacy_first["candidates"][0]["expiresAtMilliseconds"] = serde_json::json!(1);
    write_record_value(&handle, &first_task, legacy_first).await;
    let page = trash_page(&handle).await;
    assert!(page.entries().iter().any(|entry| {
        entry.reason() == TrashReason::TakeSuperseded
            && entry.original_path().as_str() == first_source.as_str()
    }));

    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 2);
    let adopted = takes
        .iter()
        .filter(|take| take.is_adopted())
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].id(), second_takes[0].id());
    let first = takes
        .iter()
        .find(|take| take.id() == first_takes[0].id())
        .expect("legacy first take");
    assert!(!first.is_adopted());
    assert!(first.trash_expires_at_milliseconds().is_some());
    let legacy_path = first.media_path().expect("legacy trash path");
    assert!(legacy_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(legacy_path)).expect("legacy media"),
        FIRST.to_vec()
    );

    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let result = std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
        .expect("recovered result");
    assert!(result.contains(&first_source));
    assert_eq!(
        std::fs::read(directory.join(&first_source)).expect("recovered media"),
        FIRST.to_vec()
    );
    let takes = candidate_takes(&handle, node.clone()).await;
    let adopted = takes
        .iter()
        .filter(|take| take.is_adopted())
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].id(), first_takes[0].id());
    let second = takes
        .iter()
        .find(|take| take.id() == second_takes[0].id())
        .expect("demoted second take");
    assert!(!second.is_adopted());
    assert!(second.trash_expires_at_milliseconds().is_some());
    let second_path = second.media_path().expect("demoted second path");
    assert!(second_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(second_path)).expect("demoted second media"),
        SECOND.to_vec()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_of_a_locked_node_is_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"locked image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "locked").await;
    write_locked_node(&handle, NODE).await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("take for locked node");
    let error = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("locked nodes need an unlock first");
    assert_eq!(error.code().as_str(), "app.node_locked");
    assert!(!directory.join("canvases/main/results/hero.json").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_tolerates_an_unrelated_snapshot_refresh() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"refreshed image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "unrelated-refresh").await;
    write_node(&handle, NODE, "unrelated refresh prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("generation");
    assert_eq!(takes.len(), 1);
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(
                    WorkspacePath::parse("entities/unrelated.xml").expect("unrelated path"),
                    b"<entity id=\"unrelated\" kind=\"prop\" name=\"Unrelated\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec(),
                    None,
                ),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("unrelated edit");
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("unrelated refresh does not stale the candidate");
    let source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("result record"),
    );
    assert_eq!(
        std::fs::read(directory.join(source)).expect("adopted media"),
        b"refreshed image"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_rejects_a_changed_output_baseline() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"first baseline image".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"second baseline image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "output-baseline").await;
    write_node(&handle, NODE, "output baseline prompt").await;
    let node = node_key(NODE);
    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first generation");
    assert_eq!(first_takes.len(), 1);
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                first_takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("first adoption");
    let first_result = std::fs::read(directory.join("canvases/main/results/hero.json")).expect("first result");
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second generation");
    assert_eq!(second_takes.len(), 1);
    std::fs::write(directory.join("canvases/main/results/hero.json"), b"{\n  \"version\": 2,\n  \"node\": \"hero\",\n  \"src\": \"media/outputs/external.png\"\n}\n").expect("change output");
    let stale = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                second_takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("a changed output baseline rejects adoption");
    assert_eq!(stale.code().as_str(), "project_model.revision_conflict");
    std::fs::write(directory.join("canvases/main/results/hero.json"), &first_result).expect("restore output");
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                second_takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("restored output baseline adopts");
    let source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("second result"),
    );
    assert_eq!(
        std::fs::read(directory.join(source)).expect("second adopted media"),
        b"second baseline image"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_keeps_an_unbaselined_other_result_file() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"adopted image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "other-result").await;
    write_node(&handle, NODE, "other result prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    std::fs::write(directory.join("canvases/main/results/hero.md"), b"external markdown").expect("other result");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh other result");
    handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect("adoption succeeds");
    assert!(directory.join("canvases/main/results/hero.json").is_file());
    assert_eq!(
        std::fs::read(directory.join("canvases/main/results/hero.md")).expect("other result kept"),
        b"external markdown".to_vec()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_cannot_overwrite_a_result_changed_since_the_baseline() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"adopted image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "changed-result").await;
    write_node(&handle, NODE, "changed result prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    let external = "{\n  \"version\": 2,\n  \"node\": \"hero\",\n  \"src\": \"media/outputs/external.png\"\n}\n";
    std::fs::write(directory.join("canvases/main/results/hero.json"), external).expect("external result");
    let error = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                takes[0].id().clone()
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("a changed result baseline rejects the write");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert_eq!(
        std::fs::read_to_string(directory.join("canvases/main/results/hero.json")).expect("external result"),
        external
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn running_task_inputs_keep_media_out_of_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"active image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "active-inputs").await;
    write_node(&handle, NODE, "active prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    handle
        .semantic_generation_execute_media_for_test(node, task.clone(), image_request())
        .await
        .expect("execute");
    let media = b"active media input".to_vec();
    let media_path = WorkspacePath::parse("media/imports/active.png").expect("media path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                media_path.clone(),
                media.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write active media");
    let mut record: serde_json::Value = record_value(&handle, &task).await;
    record["state"] = serde_json::Value::String("pending".to_owned());
    let revision = FileRevision::from_bytes(&media);
    let sources = record["sources"].as_array_mut().expect("sources");
    sources.push(serde_json::json!({
        "path": media_path.as_str(),
        "revision": revision.as_str(),
    }));
    handle
        .semantic_generation_write_record_for_test(&task, record)
        .await
        .expect("write active record");
    let retained = handle
        .trash_media(
            app::MediaTrashRequest::new().with_candidate(app::MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("active input check");
    assert!(retained.entries().is_empty());
    assert_eq!(retained.retained(), std::slice::from_ref(&media_path));
    assert!(directory.join("media/imports/active.png").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn purging_keeps_media_that_running_tasks_still_need() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"purge image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (_directory, _) = create_project(&handle, &temp, "purge-inputs").await;
    write_node(&handle, NODE, "purge prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    handle
        .semantic_generation_execute_media_for_test(node, task.clone(), image_request())
        .await
        .expect("execute");
    let media = b"pending task input".to_vec();
    let media_path = WorkspacePath::parse("media/imports/pending.png").expect("media path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                media_path.clone(),
                media.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write pending media");
    let moved = handle
        .trash_media(
            app::MediaTrashRequest::new().with_candidate(app::MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash pending media");
    assert_eq!(moved.entries().len(), 1);
    let entry = moved.entries()[0].id().clone();
    let mut record: serde_json::Value = record_value(&handle, &task).await;
    record["state"] = serde_json::Value::String("pending".to_owned());
    let revision = FileRevision::from_bytes(&media);
    let sources = record["sources"].as_array_mut().expect("sources");
    sources.push(serde_json::json!({
        "path": media_path.as_str(),
        "revision": revision.as_str(),
    }));
    handle
        .semantic_generation_write_record_for_test(&task, record)
        .await
        .expect("write pending record");
    let page = trash_page(&handle).await;
    assert!(
        page.entries()
            .iter()
            .any(|candidate| candidate.id() == &entry)
    );
    let project = handle.project_epoch().expect("epoch").project().clone();
    let report = handle
        .purge_project_trash(app::TrashPurgeApproval::everything(project, &page))
        .expect("purge handle")
        .result()
        .await
        .expect("purge");
    assert!(!report.purged().contains(&entry));
    assert!(report.retained().contains(&entry));
    assert!(
        trash_page(&handle)
            .await
            .entries()
            .iter()
            .any(|candidate| candidate.id() == &entry)
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn corrupt_task_record_does_not_block_media_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"protected image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "corrupt-record").await;
    write_node(&handle, NODE, "protected prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    handle
        .semantic_generation_execute_media_for_test(node, task.clone(), image_request())
        .await
        .expect("execute");
    let protected = b"protected input".to_vec();
    let protected_path =
        WorkspacePath::parse("media/imports/protected.png").expect("protected path");
    let unrelated = b"unrelated media".to_vec();
    let unrelated_path =
        WorkspacePath::parse("media/imports/unrelated.png").expect("unrelated path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patches([
                ProjectPatch::write(protected_path.clone(), protected.clone(), None),
                ProjectPatch::write(unrelated_path.clone(), unrelated.clone(), None),
            ]),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    let mut record: serde_json::Value = record_value(&handle, &task).await;
    record["state"] = serde_json::Value::String("pending".to_owned());
    let revision = FileRevision::from_bytes(&protected);
    record["sources"]
        .as_array_mut()
        .expect("sources")
        .push(serde_json::json!({
            "path": protected_path.as_str(),
            "revision": revision.as_str(),
        }));
    handle
        .semantic_generation_write_record_for_test(&task, record)
        .await
        .expect("write pending record");
    let corrupt = TaskId::new();
    std::fs::write(
        task_path(&directory, &corrupt),
        b"not a semantic task record",
    )
    .expect("corrupt task record");
    let request = |path: WorkspacePath, bytes: Vec<u8>| {
        app::MediaTrashRequest::new().with_candidate(app::MediaTrashCandidate::new(
            path,
            FileRevision::from_bytes(&bytes),
            TrashReason::Manual,
        ))
    };
    let moved = handle
        .trash_media(
            request(unrelated_path.clone(), unrelated.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("corrupt record does not block trash");
    assert_eq!(moved.entries().len(), 1);
    assert!(moved.retained().is_empty());
    assert!(!directory.join("media/imports/unrelated.png").exists());
    let retained = handle
        .trash_media(
            request(protected_path.clone(), protected.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("active input stays protected");
    assert!(retained.entries().is_empty());
    assert_eq!(retained.retained(), std::slice::from_ref(&protected_path));
    assert!(directory.join("media/imports/protected.png").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn an_unreadable_text_record_is_skipped_beside_media_records() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"kept image".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"text take".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"expired take".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "text-record").await;
    write_node(&handle, NODE, "kept prompt").await;
    let node = node_key(NODE);
    let kept = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("kept take");
    let text_task = TaskId::new();
    let expired_task = TaskId::new();
    let mut entry_paths = Vec::new();
    for task in [&text_task, &expired_task] {
        let discarded = handle
            .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
            .await
            .expect("discarded take");
        handle
            .discard_semantic_takes(
                app::DiscardSemanticTakes::new(
                    handle.project_epoch().expect("epoch"),
                    node.clone(),
                    vec![discarded[0].id().clone()],
                ),
                CancellationToken::new(),
            )
            .await
            .expect("discard");
        let page = trash_page(&handle).await;
        let candidate = format!("{}:0", task.as_str());
        let entry = page
            .entries()
            .iter()
            .find(|entry| entry.candidate() == Some(candidate.as_str()))
            .expect("trash entry");
        entry_paths.push(directory.join(format!(
            ".openflow/trash/entries/{}.json",
            entry.id().as_str()
        )));
    }
    let mut record = record_value(&handle, &text_task).await;
    record["engine"] = serde_json::Value::String("text".to_owned());
    let text_record = serde_json::to_vec_pretty(&record).expect("text record");
    let text_path = task_path(&directory, &text_task);
    std::fs::write(&text_path, &text_record).expect("write text record");
    handle.close_project().await.expect("close project");
    for path in &entry_paths {
        let mut entry: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).expect("entry")).expect("entry record");
        entry["removed_at"] = serde_json::Value::String("2020-01-01T00:00:00Z".to_owned());
        std::fs::write(path, serde_json::to_vec(&entry).expect("encode entry"))
            .expect("write entry");
    }

    handle
        .open_project(ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen project");
    common::wait_for_open_cleanup(&handle, &entry_paths[1]).await;
    assert!(entry_paths[0].is_file());
    let takes = candidate_takes(&handle, node).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), kept[0].id());

    handle
        .rename_symbol(
            app::RenameSubject::Reference(app::Target::symbol(
                SymbolId::parse(NODE).expect("node id"),
                Vec::new(),
            )),
            SymbolId::parse("renamed").expect("new id"),
            CancellationToken::new(),
        )
        .await
        .expect("rename node");
    let takes = candidate_takes(&handle, node_key("renamed")).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), kept[0].id());

    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let project = handle.project_epoch().expect("epoch").project().clone();
    let report = handle
        .purge_project_trash(app::TrashPurgeApproval::everything(project, &page))
        .expect("purge handle")
        .result()
        .await
        .expect("purge");
    assert_eq!(report.purged().len(), 1);
    assert_eq!(
        std::fs::read(&text_path).expect("text record kept"),
        text_record
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_migration_adoption_writes_managed_results() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, provider).await;
    let (directory, _) = create_project(&handle, &temp, "migration").await;
    write_node(&handle, NODE, "migrated prompt").await;
    let imports = directory.join("media/imports");
    std::fs::create_dir_all(&imports).expect("imports directory");
    std::fs::write(imports.join("legacy.png"), b"legacy image bytes").expect("legacy media");

    handle
        .adopt_legacy_migration_output(LegacyMigrationAdoption::new(
            NODE.to_owned(),
            "media/imports/legacy.png".to_owned(),
        ))
        .await
        .expect("adopt legacy output");

    let record =
        std::fs::read_to_string(directory.join(format!("canvases/main/results/{NODE}.json"))).expect("result");
    assert!(record.contains("media/outputs/"));
    let outputs = std::fs::read_dir(directory.join("media/outputs")).expect("outputs");
    assert_eq!(outputs.count(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_checkpoint_with_empty_identity_resumes_without_resubmitting() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (_, _) = create_project(&handle, &temp, "legacy-checkpoint").await;
    write_node(&handle, NODE, "legacy checkpoint prompt").await;
    let node = node_key(NODE);

    let accepted_task = TaskId::new();
    let poll_gate = Arc::new(tokio::sync::Notify::new());
    provider.push_generate(GenerateAction::Accepted("remote-legacy".to_owned()));
    provider.push_resume(ResumeAction::Block(Arc::clone(&poll_gate)));
    let before_generate = provider.generate_calls();
    let in_flight = tokio::spawn({
        let handle = handle.clone();
        let node = node.clone();
        let task = accepted_task.clone();
        async move {
            handle
                .semantic_generation_execute_media_for_test(node, task, image_request())
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(10), provider.resume_entered.notified())
        .await
        .expect("provider accepted submission");
    in_flight.abort();
    if let Err(error) = in_flight.await {
        assert!(error.is_cancelled());
    }
    assert_eq!(provider.generate_calls(), before_generate + 1);

    let mut record = record_value(&handle, &accepted_task).await;
    record["checkpoint"]["adapterIdentity"] = serde_json::Value::String(String::new());
    record["checkpoint"]["connectionRevision"] = serde_json::Value::String(String::new());
    record["provider"]["adapterIdentity"] = serde_json::Value::String(String::new());
    record["provider"]["connectionRevision"] = serde_json::Value::String(String::new());
    write_record_value(&handle, &accepted_task, record).await;

    provider.push_resume(ResumeAction::Complete(b"legacy recovered result".to_vec()));
    let resume_calls_before = provider.resume_calls();
    let recovered = handle
        .resume_semantic_generation(accepted_task)
        .expect("resume legacy task")
        .result()
        .await
        .expect("legacy checkpoint should resume");
    assert_eq!(recovered.len(), 1);
    assert_eq!(provider.generate_calls(), before_generate + 1);
    assert_eq!(provider.resume_calls(), resume_calls_before + 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_candidate_hides_it_and_lists_it_in_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"discard me".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-candidate").await;
    write_node(&handle, NODE, "discard prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let take_id = takes[0].id().clone();
    assert!(trash_page(&handle).await.is_empty());
    let (_, mut events) = handle.subscribe();
    let epoch = handle.project_epoch().expect("epoch");
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(epoch, node.clone(), vec![take_id.clone()]),
            CancellationToken::new(),
        )
        .await
        .expect("discard");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(report.trash().len(), 1);
    assert!(candidate_takes(&handle, node.clone()).await.is_empty());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("discarded entry");
    assert_eq!(entry.id(), &report.trash()[0]);
    assert_eq!(entry.reason(), TrashReason::CandidateDiscarded);
    assert_eq!(entry.node(), Some(NODE));
    assert_eq!(entry.candidate_index(), Some(0));
    let candidate_key = format!("{}:0", task.as_str());
    assert_eq!(entry.candidate(), Some(candidate_key.as_str()));
    let record = record_value(&handle, &task).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    let candidate_path = record["candidates"][0]["path"]
        .as_str()
        .expect("candidate path");
    assert!(directory.join(candidate_path).is_file());
    let repeated = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node,
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("idempotent discard");
    assert_eq!(repeated.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(repeated.trash(), report.trash());
    assert_eq!(trash_page(&handle).await.entries().len(), 1);
    let mut saw_trash = false;
    let mut saw_candidates = false;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match events.next().await {
                Some(AppEventDelivery::Event {
                    event: AppEvent::ProjectTrashChanged { .. },
                    ..
                }) => saw_trash = true,
                Some(AppEventDelivery::Event {
                    event:
                        AppEvent::SemanticCandidatesChanged {
                            node: event_node,
                            candidates,
                            ..
                        },
                    ..
                }) if event_node == node_key(NODE) => {
                    assert!(candidates.is_empty());
                    saw_candidates = true;
                }
                Some(_) => {}
                None => break,
            }
            if saw_trash && saw_candidates {
                break;
            }
        }
    })
    .await
    .expect("trash and candidate events");
    assert!(saw_trash);
    assert!(saw_candidates);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_an_adopted_candidate_is_rejected() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"keep adopted".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (_, _) = create_project(&handle, &temp, "discard-adopted").await;
    write_node(&handle, NODE, "adopted prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let take_id = takes[0].id().clone();
    let task = take_id.task().clone();
    adopt_candidate(&handle, node.clone(), take_id.clone()).await;
    let error = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("adopted candidate cannot be discarded");
    assert_eq!(error.code().as_str(), "app.candidate_adopted");
    assert!(trash_page(&handle).await.is_empty());
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 1);
    assert!(takes[0].is_adopted());
    let record = record_value(&handle, &task).await;
    assert_ne!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    let unknown = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node,
                vec![app::CandidateTakeId::new(TaskId::new(), 0)],
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("unknown take");
    assert_eq!(unknown.code().as_str(), "app.not_found");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restoring_a_discarded_candidate_returns_it_to_the_strip_unchanged() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"restore me".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "restore-candidate").await;
    write_node(&handle, NODE, "restore prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let take_id = takes[0].id().clone();
    let task = take_id.task().clone();
    let original_path = takes[0]
        .media_path()
        .expect("take media path")
        .to_owned();
    assert!(original_path.starts_with(".openflow/trash/files/"));
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard");
    assert!(candidate_takes(&handle, node.clone()).await.is_empty());
    let trash_id = report.trash().first().expect("trash id").clone();
    let mut record = record_value(&handle, &task).await;
    record["candidates"][0]["expiresAtMilliseconds"] = serde_json::json!(1);
    write_record_value(&handle, &task, record).await;
    let before_restore = now_milliseconds();
    handle
        .restore_trashed_media(trash_id)
        .await
        .expect("restore candidate");
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), &take_id);
    assert_eq!(takes[0].media_path(), Some(original_path.as_str()));
    assert_eq!(
        std::fs::read(directory.join(&original_path)).expect("candidate bytes"),
        b"restore me".to_vec()
    );
    let expiry = takes[0]
        .trash_expires_at_milliseconds()
        .expect("fresh expiry");
    let expected = before_restore + 7 * 24 * 60 * 60 * 1000;
    assert!((expiry - expected).abs() < 60_000);
    let record = record_value(&handle, &task).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(false));
    assert_eq!(
        record["candidates"][0]["path"].as_str(),
        Some(original_path.as_str())
    );
    let stored_expiry = record["candidates"][0]["expiresAtMilliseconds"]
        .as_i64()
        .expect("stored expiry");
    assert!((stored_expiry - expected).abs() < 60_000);
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restoring_an_orphaned_candidate_copies_it_to_a_unique_output() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"orphan bytes".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "restore-orphan").await;
    write_node(&handle, NODE, "orphan prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node, TaskId::new(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let task = takes[0].id().task().clone();
    let node_path =
        WorkspacePath::parse(&format!("canvases/main/nodes/{NODE}.xml")).expect("node path");
    let revision = handle
        .semantic_source_revision(&node_path)
        .expect("revision lookup")
        .expect("node revision");
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch"))
                .with_patch(ProjectPatch::delete(node_path, revision)),
            CancellationToken::new(),
        )
        .await
        .expect("delete node");
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("orphan entry");
    assert_eq!(entry.reason(), TrashReason::CandidateNotAdopted);
    assert_eq!(entry.node(), Some(NODE));
    let file_name = entry
        .original_path()
        .as_str()
        .rsplit('/')
        .next()
        .expect("file name")
        .to_owned();
    let (stem, extension) = file_name.rsplit_once('.').expect("extension");
    let outputs = directory.join("media/outputs");
    std::fs::create_dir_all(&outputs).expect("outputs");
    std::fs::write(outputs.join(&file_name), b"existing original").expect("existing original");
    std::fs::write(
        outputs.join(format!("{stem}-1.{extension}")),
        b"existing first",
    )
    .expect("existing first");
    let entry_id = entry.id().clone();
    let report = handle
        .restore_trash_entries(vec![entry_id.clone()])
        .await
        .expect("restore orphan");
    assert_eq!(report.outcomes().len(), 1);
    let expected_path = format!("media/outputs/{stem}-2.{extension}");
    match report.outcomes().first().expect("outcome") {
        app::TrashRestoreOutcome::ToPath { entry, path } => {
            assert_eq!(entry, &entry_id);
            assert_eq!(path.as_str(), expected_path.as_str());
        }
        other => panic!("unexpected restore outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(directory.join(&expected_path)).expect("restored bytes"),
        b"orphan bytes".to_vec()
    );
    assert_eq!(
        std::fs::read(outputs.join(&file_name)).expect("original kept"),
        b"existing original".to_vec()
    );
    assert!(trash_page(&handle).await.is_empty());
    let record = record_value(&handle, &task).await;
    assert!(
        record["candidates"]
            .as_array()
            .is_some_and(|candidates| candidates.is_empty())
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restoring_other_entries_moves_them_back_and_isolates_failures() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "restore-other").await;
    let media = b"manual media bytes".to_vec();
    let media_path = WorkspacePath::parse("media/imports/manual.png").expect("path");
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(media_path.clone(), media.clone(), None),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    let moved = handle
        .trash_media(
            app::MediaTrashRequest::new().with_candidate(app::MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    let entry_id = moved.entries()[0].id().clone();
    let unknown =
        app::TrashId::parse("00000000-0000-7000-8000-000000000000").expect("unknown trash id");
    let report = handle
        .restore_trash_entries(vec![unknown.clone(), entry_id.clone()])
        .await
        .expect("restore entries");
    assert_eq!(report.outcomes().len(), 2);
    match report.outcomes().first().expect("failed outcome") {
        app::TrashRestoreOutcome::Failed { entry, error } => {
            assert_eq!(entry, &unknown);
            assert_eq!(error.code().as_str(), "project_model.media_purged");
        }
        other => panic!("unexpected first outcome: {other:?}"),
    }
    match report.outcomes().get(1).expect("second outcome") {
        app::TrashRestoreOutcome::ToPath { entry, path } => {
            assert_eq!(entry, &entry_id);
            assert_eq!(path, &media_path);
        }
        other => panic!("unexpected second outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(directory.join(media_path.as_str())).expect("restored media"),
        media
    );
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn purge_everything_only_removes_listed_trash_entries() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"discarded candidate".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"pending candidate".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "purge-listed").await;
    write_node(&handle, NODE, "purge prompt").await;
    let node = node_key(NODE);
    let first_task = TaskId::new();
    let first_takes = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            first_task.clone(),
            image_request(),
        )
        .await
        .expect("first execute");
    let second_task = TaskId::new();
    let second_takes = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            second_task.clone(),
            image_request(),
        )
        .await
        .expect("second execute");
    let first_take_id = first_takes[0].id().clone();
    let second_take_id = second_takes[0].id().clone();
    let discard_report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![first_take_id],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard first");
    let listed_id = discard_report.trash().first().expect("listed id").clone();
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].id(), &listed_id);
    let mut hidden_id = None;
    for entry in std::fs::read_dir(directory.join(".openflow/trash/entries")).expect("entry dir") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        let id = app::TrashId::parse(stem).expect("trash id");
        if id != listed_id {
            hidden_id = Some(id);
        }
    }
    let hidden_id = hidden_id.expect("hidden pending entry");
    let project = handle.project_epoch().expect("epoch").project().clone();
    let approval = app::TrashPurgeApproval::new(
        project,
        vec![listed_id.clone(), hidden_id],
        page.digest(),
    );
    let report = handle
        .purge_project_trash(approval)
        .expect("purge handle")
        .result()
        .await
        .expect("purge");
    assert_eq!(report.purged(), std::slice::from_ref(&listed_id));
    assert!(report.retained().is_empty());
    assert!(trash_page(&handle).await.is_empty());
    let first_record = record_value(&handle, &first_task).await;
    assert!(
        first_record["candidates"]
            .as_array()
            .is_some_and(|candidates| candidates.is_empty())
    );
    let second_record = record_value(&handle, &second_task).await;
    assert!(
        second_record["candidates"]
            .as_array()
            .is_some_and(|candidates| candidates.len() == 1)
    );
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), &second_take_id);
    let second_path = second_record["candidates"][0]["path"]
        .as_str()
        .expect("second path");
    assert!(directory.join(second_path).is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn expired_hidden_pending_candidates_are_purged_on_open() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"expire pending".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "expire-pending").await;
    write_node(&handle, NODE, "expire prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let task = takes[0].id().task().clone();
    assert!(trash_page(&handle).await.is_empty());
    let candidate_path = record_value(&handle, &task).await["candidates"][0]["path"]
        .as_str()
        .expect("candidate path")
        .to_owned();
    assert!(directory.join(&candidate_path).is_file());
    handle.close_project().await.expect("close");
    let entry_path = std::fs::read_dir(directory.join(".openflow/trash/entries"))
        .expect("entry dir")
        .map(|entry| entry.expect("entry").path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".json"))
        })
        .expect("trash entry");
    let mut record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entry_path).expect("entry")).expect("record");
    record["removed_at"] = serde_json::Value::String("2020-01-01T00:00:00Z".to_owned());
    std::fs::write(&entry_path, serde_json::to_vec(&record).expect("encode")).expect("write");
    handle
        .open_project(ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen");
    common::wait_for_open_cleanup(&handle, &entry_path).await;
    assert!(trash_page(&handle).await.is_empty());
    assert!(!entry_path.exists());
    assert!(!directory.join(&candidate_path).exists());
    assert!(candidate_takes(&handle, node).await.is_empty());
    let record = record_value(&handle, &task).await;
    assert!(
        record["candidates"]
            .as_array()
            .is_some_and(|candidates| candidates.is_empty())
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn deleting_and_recreating_a_node_clears_and_restores_adoption_binding() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"readopt after delete".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "delete-readopt").await;
    write_node(&handle, NODE, "delete readopt prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task, image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    adopt_candidate(&handle, node.clone(), take_id.clone()).await;
    let binding_path = ".openflow/tasks/adoptions/canvas/main/hero.json";
    let result_file = "canvases/main/results/hero.json";
    assert!(directory.join(binding_path).is_file());
    assert!(directory.join(result_file).is_file());
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let card = app::NodeId::parse(NODE).expect("card node id");
    handle
        .delete_canvas_generation_node(canvas, card, CancellationToken::new())
        .await
        .expect("delete generation node");
    assert!(!directory.join(binding_path).exists());
    assert!(!directory.join(result_file).exists());
    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(directory.join(binding_path).is_file());
    assert!(directory.join(result_file).is_file());
    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    assert!(!directory.join(binding_path).exists());
    assert!(!directory.join(result_file).exists());
    handle.refresh_semantic_snapshot().await.expect("refresh");
    write_node(&handle, NODE, "delete readopt prompt").await;
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 1);
    assert!(!takes[0].is_adopted());
    let receipt = adopt_candidate(&handle, node.clone(), take_id).await;
    assert!(
        receipt
            .paths()
            .iter()
            .any(|path| path.as_str() == result_file)
    );
    assert!(directory.join(binding_path).is_file());
    assert!(directory.join(result_file).is_file());
    let takes = candidate_takes(&handle, node).await;
    assert_eq!(takes.len(), 1);
    assert!(takes[0].is_adopted());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn readopting_a_verified_result_without_binding_succeeds() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"verified result image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "readopt-verified").await;
    write_node(&handle, NODE, "readopt verified prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    adopt_candidate(&handle, node.clone(), take_id.clone()).await;
    let binding_path = directory.join(".openflow/tasks/adoptions/canvas/main/hero.json");
    std::fs::remove_file(&binding_path).expect("remove binding");
    adopt_candidate(&handle, node.clone(), take_id.clone()).await;
    assert!(binding_path.is_file());
    let result = std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
        .expect("result record");
    assert!(result.contains("media/outputs/hero-"));
    let mut record = record_value(&handle, &task).await;
    record["outputs"] = serde_json::json!([]);
    write_record_value(&handle, &task, record).await;
    std::fs::remove_file(&binding_path).expect("remove binding again");
    adopt_candidate(&handle, node, take_id).await;
    assert!(binding_path.is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn deleting_a_generation_symbol_permanently_removes_result_and_binding() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"permanent delete image".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "delete-permanent").await;
    write_node(&handle, NODE, "permanent delete prompt").await;
    let node = node_key(NODE);
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("execute");
    adopt_candidate(&handle, node.clone(), takes[0].id().clone()).await;
    let node_file = directory.join("canvases/main/nodes/hero.xml");
    let result_file = directory.join("canvases/main/results/hero.json");
    let binding_file = directory.join(".openflow/tasks/adoptions/canvas/main/hero.json");
    assert!(node_file.is_file());
    assert!(result_file.is_file());
    assert!(binding_file.is_file());
    handle
        .delete_semantic_symbol_permanently(
            handle.project_epoch().expect("epoch"),
            node,
            CancellationToken::new(),
        )
        .await
        .expect("delete generation symbol");
    assert!(!node_file.exists());
    assert!(!result_file.exists());
    assert!(!binding_file.exists());
    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(node_file.is_file());
    assert!(result_file.is_file());
    assert!(binding_file.is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_demoted_referenced_candidate_keeps_its_output_file() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"first referenced take".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"second referenced take".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-referenced").await;
    write_node(&handle, NODE, "referenced discard prompt").await;
    let node = node_key(NODE);
    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    let first_take_id = first_takes[0].id().clone();
    adopt_candidate(&handle, node.clone(), first_take_id.clone()).await;
    let first_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("first result"),
    );
    assert!(directory.join(&first_source).is_file());
    handle
        .checkpoint_project("referenced adoption".to_owned())
        .expect("checkpoint task")
        .result()
        .await
        .expect("checkpoint")
        .expect("commit");
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    adopt_candidate(&handle, node.clone(), second_takes[0].id().clone()).await;
    assert!(directory.join(&first_source).is_file());
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 2);
    let demoted = takes
        .iter()
        .find(|take| take.id() == &first_take_id)
        .expect("demoted take");
    assert_eq!(demoted.media_path(), Some(first_source.as_str()));
    assert!(!demoted.is_adopted());
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![first_take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard referenced demoted take");
    assert_eq!(report.discarded(), std::slice::from_ref(&first_take_id));
    assert!(report.trash().is_empty());
    assert_eq!(
        std::fs::read(directory.join(&first_source)).expect("referenced output"),
        b"first referenced take"
    );
    let takes = candidate_takes(&handle, node.clone()).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), second_takes[0].id());
    let record = record_value(&handle, first_take_id.task()).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_candidate_in_the_candidates_directory_moves_it_to_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"candidates directory take".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-candidates-dir").await;
    write_node(&handle, NODE, "candidates directory prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    let mut record = record_value(&handle, &task).await;
    let trash_file = record["candidates"][0]["path"]
        .as_str()
        .expect("trash candidate path")
        .to_owned();
    assert!(trash_file.starts_with(".openflow/trash/files/"));
    let file_name = trash_file
        .rsplit('/')
        .next()
        .expect("candidate file name")
        .to_owned();
    let candidate_bound_path = format!(".openflow/tasks/candidates/{file_name}");
    let bytes = std::fs::read(directory.join(&trash_file)).expect("candidate bytes");
    std::fs::create_dir_all(directory.join(".openflow/tasks/candidates"))
        .expect("candidates directory");
    std::fs::write(directory.join(&candidate_bound_path), bytes).expect("write candidate");
    let old_trash_id = trash_file
        .strip_prefix(".openflow/trash/files/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(id, _)| id.to_owned())
        .expect("trash id");
    std::fs::remove_file(directory.join(format!(".openflow/trash/entries/{old_trash_id}.json")))
        .expect("remove old trash entry");
    std::fs::remove_dir_all(directory.join(format!(".openflow/trash/files/{old_trash_id}")))
        .expect("remove old trash files");
    record["candidates"][0]["path"] = serde_json::Value::String(candidate_bound_path.clone());
    write_record_value(&handle, &task, record).await;
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard candidates directory take");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(report.trash().len(), 1);
    assert!(!directory.join(&candidate_bound_path).exists());
    let record = record_value(&handle, &task).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    let new_trash_path = record["candidates"][0]["path"]
        .as_str()
        .expect("new candidate path")
        .to_owned();
    assert_ne!(new_trash_path, candidate_bound_path);
    assert!(new_trash_path.starts_with(".openflow/trash/files/"));
    assert_eq!(
        std::fs::read(directory.join(&new_trash_path)).expect("trashed candidate"),
        b"candidates directory take"
    );
    assert!(candidate_takes(&handle, node).await.is_empty());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("discarded entry");
    assert_eq!(entry.id(), &report.trash()[0]);
    assert_eq!(entry.reason(), TrashReason::CandidateDiscarded);
    assert_eq!(entry.node(), Some(NODE));
    assert_eq!(
        entry.candidate(),
        Some(format!("{}:0", task.as_str()).as_str())
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_candidate_after_node_rename_updates_the_trash_entry() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"renamed candidate".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-renamed").await;
    write_node(&handle, NODE, "renamed discard prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    let entries_directory = directory.join(".openflow/trash/entries");
    let entry_file = std::fs::read_dir(&entries_directory)
        .expect("entries directory")
        .map(|entry| entry.expect("entry").path())
        .find(|path| path.extension().and_then(|extension| extension.to_str()) == Some("json"))
        .expect("trash entry file");
    let entry_id = app::TrashId::parse(
        entry_file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("entry stem"),
    )
    .expect("trash id");
    handle
        .rename_symbol(
            app::RenameSubject::Reference(app::Target::symbol(
                SymbolId::parse(NODE).expect("node id"),
                Vec::new(),
            )),
            SymbolId::parse("renamed").expect("new id"),
            CancellationToken::new(),
        )
        .await
        .expect("rename node");
    let renamed_node = node_key("renamed");
    let record = record_value(&handle, &task).await;
    assert_eq!(record["node"].as_str(), Some("renamed"));
    let mut entry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entry_file).expect("entry"))
            .expect("entry json");
    assert_eq!(entry["symbol"].as_str(), Some("renamed"));
    entry["symbol"] = serde_json::Value::String(NODE.to_owned());
    std::fs::write(
        &entry_file,
        serde_json::to_vec_pretty(&entry).expect("encode entry"),
    )
    .expect("write legacy entry");
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                renamed_node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard renamed candidate");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(report.trash(), std::slice::from_ref(&entry_id));
    assert!(candidate_takes(&handle, renamed_node).await.is_empty());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("discarded entry");
    assert_eq!(entry.id(), &entry_id);
    assert_eq!(entry.reason(), TrashReason::CandidateDiscarded);
    assert_eq!(entry.node(), Some("renamed"));
    assert_eq!(
        entry.candidate(),
        Some(format!("{}:0", task.as_str()).as_str())
    );
    let record = record_value(&handle, &task).await;
    assert_eq!(record["node"].as_str(), Some("renamed"));
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn switching_after_adoption_rejects_a_tampered_active_output() {
    const FIRST: &[u8] = b"first adopted take";
    const SECOND: &[u8] = b"second adopted take";
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(FIRST.to_vec()));
    provider.push_generate(GenerateAction::Complete(SECOND.to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "verify-switch-baseline").await;
    write_node(&handle, NODE, "verify switch baseline prompt").await;
    let node = node_key(NODE);
    let first_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("first take");
    adopt_candidate(&handle, node.clone(), first_takes[0].id().clone()).await;
    let first_source = adopted_media_source(
        &std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("first result"),
    );
    let second_takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), TaskId::new(), image_request())
        .await
        .expect("second take");
    std::fs::write(directory.join(&first_source), b"tampered adopted output")
        .expect("tamper adopted output");
    let stale = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                second_takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("a tampered adopted output rejects the switch");
    assert_eq!(stale.code().as_str(), "project_model.revision_conflict");
    assert!(directory.join(&first_source).is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_trashed_candidate_with_missing_entry_json_recreates_the_trash_entry() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"recreate trash entry".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "recreate-trash-entry").await;
    write_node(&handle, NODE, "recreate prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let take_id = takes[0].id().clone();
    let record = record_value(&handle, &task).await;
    let trashed_path = candidate_path(&record);
    assert!(trashed_path.starts_with(".openflow/trash/files/"));
    let file_name = trashed_path
        .rsplit('/')
        .next()
        .expect("candidate file name")
        .to_owned();
    let trash_id = trashed_path
        .strip_prefix(".openflow/trash/files/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(id, _)| app::TrashId::parse(id).expect("trash id"))
        .expect("trash id path");
    std::fs::remove_file(
        directory.join(format!(".openflow/trash/entries/{}.json", trash_id.as_str())),
    )
    .expect("remove trash entry");
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard with missing trash entry");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(report.trash(), std::slice::from_ref(&trash_id));
    assert!(candidate_takes(&handle, node).await.is_empty());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("recreated trash entry");
    assert_eq!(entry.id(), &trash_id);
    assert_eq!(entry.reason(), TrashReason::CandidateDiscarded);
    assert_eq!(entry.node(), Some(NODE));
    assert_eq!(
        entry.original_path().as_str(),
        format!(".openflow/tasks/candidates/{file_name}").as_str()
    );
    assert_eq!(
        entry.candidate(),
        Some(format!("{}:0", task.as_str()).as_str())
    );
    let record = record_value(&handle, &task).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    let expiry = record["candidates"][0]["expiresAtMilliseconds"]
        .as_i64()
        .expect("updated expiry");
    let expected = now_milliseconds() + 7 * 24 * 60 * 60 * 1000;
    assert!((expiry - expected).abs() < 60_000);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_an_unreferenced_demoted_output_moves_it_to_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"demoted output".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-demoted-output").await;
    write_node(&handle, NODE, "demoted output prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    adopt_candidate(&handle, node.clone(), take_id.clone()).await;
    let record = record_value(&handle, &task).await;
    let output_path = candidate_path(&record);
    assert!(output_path.starts_with("media/outputs/"));
    assert!(directory.join(&output_path).is_file());
    std::fs::remove_file(directory.join(".openflow/tasks/adoptions/canvas/main/hero.json"))
        .expect("remove adoption binding");
    std::fs::remove_file(directory.join("canvases/main/results/hero.json"))
        .expect("remove result reference");
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard unreferenced demoted output");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert_eq!(report.trash().len(), 1);
    assert!(!directory.join(&output_path).exists());
    let record = record_value(&handle, &task).await;
    let trashed_path = candidate_path(&record);
    assert!(trashed_path.starts_with(".openflow/trash/files/"));
    assert!(directory.join(&trashed_path).is_file());
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let entry = page.entries().first().expect("discarded output entry");
    assert_eq!(entry.id(), &report.trash()[0]);
    assert_eq!(entry.reason(), TrashReason::CandidateDiscarded);
    assert_eq!(entry.original_path().as_str(), output_path.as_str());
    assert_eq!(entry.node(), Some(NODE));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_candidate_with_missing_file_marks_it_discarded() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"missing candidate file".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-missing-file").await;
    write_node(&handle, NODE, "missing file prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    let record = record_value(&handle, &task).await;
    let trashed_path = candidate_path(&record);
    assert!(trashed_path.starts_with(".openflow/trash/files/"));
    let trash_id = trashed_path
        .strip_prefix(".openflow/trash/files/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(id, _)| id.to_owned())
        .expect("trash id path");
    std::fs::remove_file(directory.join(&trashed_path)).expect("remove candidate file");
    std::fs::remove_file(directory.join(format!(".openflow/trash/entries/{trash_id}.json")))
        .expect("remove trash entry");
    let report = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect("discard missing candidate file");
    assert_eq!(report.discarded(), std::slice::from_ref(&take_id));
    assert!(report.trash().is_empty());
    assert!(candidate_takes(&handle, node).await.is_empty());
    let record = record_value(&handle, &task).await;
    assert_eq!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_tampered_candidate_file_is_rejected() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"authentic candidate bytes".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-tampered").await;
    write_node(&handle, NODE, "tampered prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    let take_id = takes[0].id().clone();
    let record = record_value(&handle, &task).await;
    let trashed_path = candidate_path(&record);
    assert!(trashed_path.starts_with(".openflow/trash/files/"));
    let trash_id = trashed_path
        .strip_prefix(".openflow/trash/files/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(id, _)| id.to_owned())
        .expect("trash id path");
    std::fs::write(directory.join(&trashed_path), b"tampered bytes").expect("tamper candidate");
    std::fs::remove_file(directory.join(format!(".openflow/trash/entries/{trash_id}.json")))
        .expect("remove trash entry");
    let error = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("tampered candidate is rejected");
    assert_eq!(error.code().as_str(), "app.conflict");
    let takes = candidate_takes(&handle, node).await;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), &take_id);
    let record = record_value(&handle, &task).await;
    assert_ne!(record["candidates"][0]["discarded"].as_bool(), Some(true));
    assert!(trash_page(&handle).await.is_empty());
    assert_eq!(
        std::fs::read(directory.join(&trashed_path)).expect("tampered candidate kept"),
        b"tampered bytes"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn discarding_a_batch_that_fails_midway_cleans_up_created_trash_directories() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"first batch take".to_vec()));
    provider.push_generate(GenerateAction::Complete(b"second batch take".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "discard-batch-cleanup").await;
    write_node(&handle, NODE, "batch cleanup prompt").await;
    let node = node_key(NODE);
    let first_task = TaskId::new();
    let first_takes = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            first_task.clone(),
            image_request(),
        )
        .await
        .expect("first execute");
    let second_task = TaskId::new();
    let second_takes = handle
        .semantic_generation_execute_media_for_test(
            node.clone(),
            second_task.clone(),
            image_request(),
        )
        .await
        .expect("second execute");
    let first_take_id = first_takes[0].id().clone();
    let second_take_id = second_takes[0].id().clone();
    adopt_candidate(&handle, node.clone(), second_take_id.clone()).await;
    let first_record = record_value(&handle, &first_task).await;
    let trashed_path = candidate_path(&first_record);
    assert!(trashed_path.starts_with(".openflow/trash/files/"));
    let file_name = trashed_path
        .rsplit('/')
        .next()
        .expect("candidate file name")
        .to_owned();
    let candidate_bound_path = format!(".openflow/tasks/candidates/{file_name}");
    let bytes = std::fs::read(directory.join(&trashed_path)).expect("candidate bytes");
    let old_trash_id = trashed_path
        .strip_prefix(".openflow/trash/files/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(id, _)| id.to_owned())
        .expect("trash id path");
    std::fs::create_dir_all(directory.join(".openflow/tasks/candidates"))
        .expect("candidates directory");
    std::fs::write(directory.join(&candidate_bound_path), bytes).expect("move candidate back");
    std::fs::remove_file(directory.join(format!(".openflow/trash/entries/{old_trash_id}.json")))
        .expect("remove trash entry");
    std::fs::remove_dir_all(directory.join(format!(".openflow/trash/files/{old_trash_id}")))
        .expect("remove old trash directory");
    let mut first_record = record_value(&handle, &first_task).await;
    first_record["candidates"][0]["path"] =
        serde_json::Value::String(candidate_bound_path.clone());
    write_record_value(&handle, &first_task, first_record).await;
    let trash_directories_before = std::fs::read_dir(directory.join(".openflow/trash/files"))
        .expect("trash files directory")
        .map(|entry| entry.expect("trash entry").file_name())
        .collect::<BTreeSet<_>>();
    let error = handle
        .discard_semantic_takes(
            app::DiscardSemanticTakes::new(
                handle.project_epoch().expect("epoch"),
                node.clone(),
                vec![first_take_id.clone(), second_take_id.clone()],
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("adopted take rejects the batch");
    assert_eq!(error.code().as_str(), "app.candidate_adopted");
    let trash_directories_after = std::fs::read_dir(directory.join(".openflow/trash/files"))
        .expect("trash files directory")
        .map(|entry| entry.expect("trash entry").file_name())
        .collect::<BTreeSet<_>>();
    assert_eq!(trash_directories_after, trash_directories_before);
    assert!(directory.join(&candidate_bound_path).is_file());
    let first_record = record_value(&handle, &first_task).await;
    assert_ne!(first_record["candidates"][0]["discarded"].as_bool(), Some(true));
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_without_output_baseline_rejects_unverified_existing_result() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedLedgerProvider::new());
    provider.push_generate(GenerateAction::Complete(b"unbaselined adoption".to_vec()));
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let (directory, _) = create_project(&handle, &temp, "adopt-without-baseline").await;
    write_node(&handle, NODE, "unbaselined prompt").await;
    let node = node_key(NODE);
    let task = TaskId::new();
    let takes = handle
        .semantic_generation_execute_media_for_test(node.clone(), task.clone(), image_request())
        .await
        .expect("execute");
    assert_eq!(takes.len(), 1);
    let mut record = record_value(&handle, &task).await;
    record["outputs"] = serde_json::json!([]);
    write_record_value(&handle, &task, record).await;
    let external = "{\n  \"version\": 2,\n  \"node\": \"hero\",\n  \"src\": \"media/outputs/external.png\"\n}\n";
    std::fs::write(directory.join("canvases/main/results/hero.json"), external)
        .expect("external result");
    let error = handle
        .adopt_semantic_take(
            AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node,
                takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("unverified existing result rejects adoption");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert_eq!(
        std::fs::read_to_string(directory.join("canvases/main/results/hero.json"))
            .expect("external result preserved"),
        external
    );
    app.shutdown().await.expect("shutdown");
}
