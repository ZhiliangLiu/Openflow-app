use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::{Value, json};

use agent::*;

type StoredFiles = HashMap<(String, String), (Vec<u8>, String)>;

#[derive(Clone)]
struct MemorySessions {
    files: Arc<Mutex<StoredFiles>>,
    revision: Arc<AtomicU64>,
}

impl MemorySessions {
    fn new() -> Self {
        Self {
            files: Arc::new(Mutex::new(HashMap::new())),
            revision: Arc::new(AtomicU64::new(1)),
        }
    }

    fn next_revision(&self) -> SessionRevision {
        SessionRevision::from_host(format!(
            "rev-{}",
            self.revision.fetch_add(1, Ordering::SeqCst)
        ))
    }

    fn bytes(&self, workspace: &WorkspaceId, file: &SessionFile) -> Vec<u8> {
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        self.files.lock().unwrap()[&key].0.clone()
    }
}

impl SessionStore for MemorySessions {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            Ok(files
                .iter()
                .filter(|((root, _), _)| root == workspace.as_str())
                .filter_map(|((_, file), (bytes, revision))| {
                    let file = SessionFile::parse(file).ok()?;
                    Some(SessionListing::new(
                        file,
                        SessionRevision::from_host(revision.clone()),
                        0,
                        bytes.len() as u64,
                    ))
                })
                .collect())
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            let (bytes, revision) = files
                .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
                .cloned()
                .ok_or(AgentError::SessionNotFound)?;
            Ok(StoredSession {
                bytes,
                revision: SessionRevision::from_host(revision),
            })
        })
    }

    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        let revision = self.next_revision();
        Box::pin(async move {
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self.files.lock().unwrap();
            if files.contains_key(&key) {
                return Err(AgentError::SessionWriteConflict);
            }
            files.insert(key, (bytes, revision.as_str().to_owned()));
            Ok(revision)
        })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        let revision = self.next_revision();
        Box::pin(async move {
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self.files.lock().unwrap();
            let Some((stored, current)) = files.get_mut(&key) else {
                return Err(AgentError::SessionNotFound);
            };
            if current != expected.as_str() {
                return Err(AgentError::SessionWriteConflict);
            }
            *stored = bytes;
            *current = revision.as_str().to_owned();
            Ok(revision)
        })
    }
}

#[derive(Clone, Default)]
struct MemoryWorkspaceFiles {
    files: Arc<Mutex<BTreeMap<PathBuf, Vec<u8>>>>,
    removed: Arc<Mutex<Vec<PathBuf>>>,
}

impl MemoryWorkspaceFiles {
    fn insert(&self, path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(path.into(), bytes.into());
    }

    fn removed_paths(&self) -> Vec<PathBuf> {
        self.removed.lock().unwrap().clone()
    }
}

impl WorkspaceFiles for MemoryWorkspaceFiles {
    fn read(&self, path: PathBuf) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            self.files
                .lock()
                .unwrap()
                .get(&path)
                .cloned()
                .ok_or(AgentError::AttachmentInvalid)
        })
    }

    fn write(
        &self,
        path: PathBuf,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            self.files.lock().unwrap().insert(path, bytes);
            Ok(())
        })
    }

    fn metadata(
        &self,
        path: PathBuf,
    ) -> futures::future::BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            let Some(bytes) = files.get(&path) else {
                return Err(AgentError::AttachmentInvalid);
            };
            Ok(WorkspaceFileMetadata {
                is_directory: false,
                is_file: true,
                is_symlink: false,
                size: bytes.len() as u64,
                modified_at_ms: 0,
            })
        })
    }

    fn create_directory(
        &self,
        _path: PathBuf,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn remove_file(&self, path: PathBuf) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            self.files.lock().unwrap().remove(&path);
            self.removed.lock().unwrap().push(path);
            Ok(())
        })
    }

    fn remove_directory(
        &self,
        _path: PathBuf,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn copy(
        &self,
        from: PathBuf,
        to: PathBuf,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let mut files = self.files.lock().unwrap();
            let bytes = files
                .get(&from)
                .cloned()
                .ok_or(AgentError::AttachmentInvalid)?;
            files.insert(to, bytes);
            Ok(())
        })
    }

    fn list(
        &self,
        _path: PathBuf,
    ) -> futures::future::BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[derive(Clone)]
struct MemoryExecutionHost {
    files: Arc<MemoryWorkspaceFiles>,
}

impl ExecutionHost for MemoryExecutionHost {
    fn environment<'a>(
        &'a self,
        request: ExecutionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ExecutionEnvironment, AgentError>> {
        Box::pin(async move {
            Ok(ExecutionEnvironment::new(
                PathBuf::from(request.workspace.as_str()),
                Vec::new(),
                PathBuf::from("/tmp"),
            ))
        })
    }

    fn files<'a>(
        &'a self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>> {
        let files = self.files.clone() as Arc<dyn WorkspaceFiles>;
        Box::pin(async move { Ok(files) })
    }
}

#[derive(Clone, Default)]
struct RecordingAttachments {
    published: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    publish_calls: Arc<AtomicUsize>,
    read_calls: Arc<AtomicUsize>,
    snapshot_calls: Arc<Mutex<Vec<String>>>,
    fail_snapshot_on: Arc<Mutex<Option<String>>>,
    fail_read: Arc<Mutex<Option<AgentError>>>,
}

impl RecordingAttachments {
    fn publish_count(&self) -> usize {
        self.publish_calls.load(Ordering::SeqCst)
    }

    fn read_count(&self) -> usize {
        self.read_calls.load(Ordering::SeqCst)
    }

    fn snapshot_urls(&self) -> Vec<String> {
        self.snapshot_calls.lock().unwrap().clone()
    }

    fn set_fail_snapshot_on(&self, url: impl Into<String>) {
        *self.fail_snapshot_on.lock().unwrap() = Some(url.into());
    }

    fn set_fail_read(&self, error: AgentError) {
        *self.fail_read.lock().unwrap() = Some(error);
    }
}

impl AttachmentStore for RecordingAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move {
            self.snapshot_calls
                .lock()
                .unwrap()
                .push(source.path.clone());
            if self.fail_snapshot_on.lock().unwrap().as_deref() == Some(source.path.as_str()) {
                return Err(AgentError::AttachmentInvalid);
            }
            let copied_path = format!(
                ".agent/attachments/snap-{}.bin",
                self.snapshot_calls.lock().unwrap().len()
            );
            Ok(MentionMedia::new(copied_path, source.mime_type))
        })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            self.read_calls.fetch_add(1, Ordering::SeqCst);
            if let Some(error) = self.fail_read.lock().unwrap().clone() {
                return Err(error);
            }
            self.published
                .lock()
                .unwrap()
                .get(&reference.id)
                .cloned()
                .ok_or(AgentError::AttachmentReadFailed)
        })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async move {
            self.publish_calls.fetch_add(1, Ordering::SeqCst);
            let bytes = image.bytes.len() as u64;
            let path = format!(".agent/attachments/{}.png", image.id);
            self.published
                .lock()
                .unwrap()
                .insert(image.id.clone(), image.bytes);
            Ok(ImageReference {
                id: image.id,
                path: path.clone(),
                source_path: path,
                mime_type: image.mime_type,
                bytes,
                note: None,
            })
        })
    }
}

struct ApprovingQuestions;

impl QuestionSink for ApprovingQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async {
            let mut values = serde_json::Map::new();
            values.insert("decision".to_owned(), Value::String("approve".to_owned()));
            Ok(QuestionAnswer { values })
        })
    }
}

struct StaticSkills {
    skills: Vec<SkillEntry>,
}

impl SkillCatalog for StaticSkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        let skills = self.skills.clone();
        Box::pin(async move {
            Ok(PromptResources {
                platform: "test".to_owned(),
                time_zone: "UTC".to_owned(),
                skills,
                ..PromptResources::default()
            })
        })
    }
}

struct EmptyTeams;

impl TeamCatalog for EmptyTeams {
    fn list(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async { Ok(TeamDefinition::default()) })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _path: String,
        _content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct AcceptingAdmission;

impl RunAdmission for AcceptingAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct EmptyAutomations;

struct EmptyLease;

impl AutomationStore for EmptyAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Ok(Box::new(EmptyLease) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        Box::pin(async {
            Ok(AutomationSnapshot {
                bytes: None,
                revision: AutomationRevision::from_host("empty"),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        _directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        Box::pin(async { Ok(None) })
    }
}

impl AutomationLease for EmptyLease {
    fn replace<'lease>(
        &'lease self,
        _expected: &'lease AutomationRevision,
        _bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async { Ok(AutomationRevision::from_host("next")) })
    }
}

struct FakeClock;

impl Clock for FakeClock {
    fn wall_time_ms(&self) -> i64 {
        1_700_000_000_000
    }

    fn sleep(
        &self,
        _duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct NoTools;

impl ToolProvider for NoTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct RejectReasoningResolver {
    reject: providers::ThinkingLevel,
}

impl ModelResolver for RejectReasoningResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        let reject = self.reject;
        Box::pin(async move {
            if request.thinking_level == Some(reject) {
                return Err(AgentError::UnsupportedReasoningEffort);
            }
            Ok(ModelSelection::new(
                request.provider_id,
                request
                    .protocol
                    .unwrap_or(providers::Protocol::OpenAiCompletions),
                request.model_id,
                100_000,
                4_096,
            ))
        })
    }
}

struct FixedResolver {
    selection: ModelSelection,
}

impl ModelResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        let selection = self.selection.clone();
        Box::pin(async move { Ok(selection) })
    }
}

type ScriptedTurn = Result<Vec<providers::TextEvent>, providers::ProviderError>;

#[derive(Clone, Default)]
struct ScriptedModel {
    turns: Arc<Mutex<VecDeque<ScriptedTurn>>>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
}

impl ScriptedModel {
    fn new(turns: Vec<ScriptedTurn>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(turns.into_iter().collect())),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<providers::TextRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ModelStream for ScriptedModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        self.requests.lock().unwrap().push(request);
        let next = self.turns.lock().unwrap().pop_front();
        Box::pin(async move {
            match next {
                Some(Ok(events)) => {
                    let mapped = events.into_iter().map(Ok).collect::<Vec<_>>();
                    Ok(Box::pin(stream::iter(mapped)) as ModelEvents)
                }
                Some(Err(error)) => Err(error),
                None => Ok(Box::pin(stream::iter(vec![
                    Ok(providers::TextEvent::TextDelta {
                        block_id: "t0".to_owned(),
                        text: "ok".to_owned(),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::Stop,
                    }),
                ])) as ModelEvents),
            }
        })
    }
}

fn default_selection(protocol: providers::Protocol) -> ModelSelection {
    ModelSelection::new("provider", protocol, "model", 100_000, 4_096)
        .with_connection_revision("rev-1")
}

fn test_workspace() -> WorkspaceId {
    WorkspaceId::parse("/tmp/agent-context-test").unwrap()
}

fn build_runtime(
    model: Arc<dyn ModelStream>,
    resolver: Arc<dyn ModelResolver>,
    sessions: Arc<MemorySessions>,
    attachments: Arc<RecordingAttachments>,
    files: Arc<MemoryWorkspaceFiles>,
    skills: Vec<SkillEntry>,
    max_request_image_bytes: Option<u64>,
) -> AgentRuntime {
    let mut deps = AgentDependencies::new(
        model,
        resolver,
        sessions,
        attachments,
        Arc::new(ApprovingQuestions),
        Arc::new(StaticSkills { skills }),
        Arc::new(EmptyTeams),
        Arc::new(AcceptingAdmission),
        Arc::new(EmptyAutomations),
        Arc::new(FakeClock),
        Arc::new(NoTools),
    )
    .with_execution_host(Arc::new(MemoryExecutionHost { files }))
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    });
    if let Some(limit) = max_request_image_bytes {
        deps = deps.with_max_request_image_bytes(limit);
    }
    AgentRuntime::new(deps).expect("runtime")
}

fn collect_text_blocks(request: &providers::TextRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter_map(|block| match block {
            providers::MessageBlock::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn text_attachment_inlines_utf8_strips_bom_and_omits_body_from_footnote() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert("notes.txt", b"\xEF\xBB\xBFhello from file".to_vec());

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let mut message = UserMessage::new("summarize");
    message.attachments = vec![Attachment::new("notes.txt", "notes.txt", "text/plain")];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let texts = collect_text_blocks(&requests[0]);
    let inlined = texts
        .iter()
        .find(|text| text.contains("<attachment name=\"notes.txt\" path=\"notes.txt\">"))
        .expect("expected attachment block");
    assert!(inlined.contains("hello from file"));
    assert!(!inlined.contains('\u{feff}'));
    let footnote = texts
        .iter()
        .find(|text| text.contains("Attachments:"))
        .expect("expected attachment footnote");
    assert!(!footnote.contains("hello from file"));
}

#[tokio::test]
async fn text_attachment_rejects_empty_invalid_utf8_over_bytes_and_over_chars() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert("empty.txt", Vec::new());
    files.insert("bad.txt", vec![0xff, 0xfe, 0xfd]);
    files.insert(
        "too_many_bytes.txt",
        vec![b'a'; MAX_TEXT_ATTACHMENT_BYTES + 1],
    );
    files.insert(
        "too_many_chars.txt",
        "a".repeat(MAX_TEXT_ATTACHMENT_CHARS + 1).into_bytes(),
    );

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    for path in [
        "empty.txt",
        "bad.txt",
        "too_many_bytes.txt",
        "too_many_chars.txt",
    ] {
        let mut message = UserMessage::new("check");
        message.attachments = vec![Attachment::new(path, path, "text/plain")];
        let error = runtime
            .send(&session, message, RunOptions::new(selection.clone()))
            .await
            .err()
            .expect("expected invalid attachment error");
        assert_eq!(error, AgentError::AttachmentInvalid);
    }
    assert!(model.requests().is_empty());
}

#[tokio::test]
async fn image_attachment_persists_entry_reuses_cache_and_offloads_oldest_with_thinking_invalidation()
 {
    let model = Arc::new(ScriptedModel::new(vec![
        Ok(vec![
            providers::TextEvent::ThinkingDelta {
                block_id: "th0".to_owned(),
                text: "reasoning about first image".to_owned(),
            },
            providers::TextEvent::ReasoningReplay {
                block_id: "th0".to_owned(),
                data: providers::ReasoningReplay::new(
                    "provider",
                    providers::Protocol::OpenAiCompletions,
                    json!({"sig": "replay-1"}),
                ),
            },
            providers::TextEvent::TextDelta {
                block_id: "t0".to_owned(),
                text: "saw first".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ]),
        Ok(vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "saw second".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ]),
    ]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert("first.png", vec![1u8; 60]);
    files.insert("second.png", vec![2u8; 60]);

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        attachments.clone(),
        files,
        Vec::new(),
        Some(100),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let mut first = UserMessage::new("first image");
    first.attachments = vec![Attachment::new("first.png", "first.png", "image/png")];
    let SendOutcome::Prepared(run1) = runtime
        .send(&session, first, RunOptions::new(selection.clone()))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run1.start().unwrap();
    assert_eq!(run1.completion().await, RunOutcome::Completed);
    assert_eq!(attachments.publish_count(), 1);
    assert_eq!(attachments.read_count(), 2);

    let mut second = UserMessage::new("second image");
    second.attachments = vec![Attachment::new("second.png", "second.png", "image/png")];
    let SendOutcome::Prepared(run2) = runtime
        .send(&session, second, RunOptions::new(selection.clone()))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run2.start().unwrap();
    assert_eq!(run2.completion().await, RunOutcome::Completed);
    assert_eq!(attachments.publish_count(), 2);

    let raw_jsonl = String::from_utf8(sessions.bytes(&test_workspace(), session.file())).unwrap();
    assert!(raw_jsonl.contains("openflowImageAttachment"));
    assert!(raw_jsonl.contains("openflowImageOffload"));

    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let second_request_images = requests[1]
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter(|block| matches!(block, providers::MessageBlock::Image { .. }))
        .count();
    assert_eq!(second_request_images, 1);
    let has_thinking_replay = requests[1]
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .any(|block| matches!(block, providers::MessageBlock::Thinking { .. }));
    assert!(!has_thinking_replay);
}

#[tokio::test]
async fn image_budget_overflow_offloads_all_images_in_one_rebuild() {
    let model = Arc::new(ScriptedModel::new(vec![Ok(vec![
        providers::TextEvent::TextDelta {
            block_id: "text".to_owned(),
            text: "ok".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ])]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    for index in 0..6 {
        files.insert(format!("img-{index}.png"), vec![9u8; 50]);
    }

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        Some(40),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let mut message = UserMessage::new("too many images");
    message.attachments = (0..6)
        .map(|index| {
            Attachment::new(
                format!("img-{index}.png"),
                format!("img-{index}.png"),
                "image/png",
            )
        })
        .collect();
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let images = requests[0]
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter(|block| matches!(block, providers::MessageBlock::Image { .. }))
        .count();
    assert_eq!(images, 0);
}

#[tokio::test]
async fn image_budget_accounts_for_base64_expansion_and_offloads_in_one_commit() {
    let model = Arc::new(ScriptedModel::new(vec![Ok(vec![
        providers::TextEvent::TextDelta {
            block_id: "text".to_owned(),
            text: "ok".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ])]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    for index in 0..9 {
        files.insert(format!("large-{index}.png"), vec![7u8; 2 * 1024 * 1024]);
    }

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let mut message = UserMessage::new("large images");
    message.attachments = (0..9)
        .map(|index| {
            Attachment::new(
                format!("large-{index}.png"),
                format!("large-{index}.png"),
                "image/png",
            )
        })
        .collect();
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let mut image_count = 0usize;
    let mut encoded_bytes = 0u64;
    for message in &requests[0].messages {
        for block in &message.blocks {
            let images: Vec<&providers::MediaInput> = match block {
                providers::MessageBlock::Image { input } => vec![input],
                providers::MessageBlock::ToolResult { images, .. } => images.iter().collect(),
                _ => Vec::new(),
            };
            for input in images {
                if let providers::MediaInputSource::Bytes(bytes) = &input.source {
                    encoded_bytes += (bytes.len() as u64).div_ceil(3) * 4;
                    image_count += 1;
                }
            }
        }
    }
    assert_eq!(image_count, 7);
    assert!(encoded_bytes <= DEFAULT_MAX_REQUEST_IMAGE_BYTES);
    let stored = String::from_utf8(sessions.bytes(&test_workspace(), session.file())).unwrap();
    let offloads: Vec<Value> = stored
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| {
            entry.get("customType").and_then(Value::as_str) == Some("openflowImageOffload")
        })
        .collect();
    assert_eq!(offloads.len(), 1);
    assert_eq!(
        offloads[0]
            .get("data")
            .and_then(|data| data.get("images"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2)
    );
}

#[tokio::test]
async fn image_read_hash_mismatch_returns_attachment_invalid() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    attachments.set_fail_read(AgentError::AttachmentInvalid);
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert("img.png", vec![1u8; 16]);

    let runtime = build_runtime(
        model,
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let mut message = UserMessage::new("inspect");
    message.attachments = vec![Attachment::new("img.png", "img.png", "image/png")];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(
        run.completion().await,
        RunOutcome::Failed(AgentError::AttachmentInvalid)
    );
}

#[tokio::test]
async fn mention_validation_rejects_invalid_uuid_unknown_marker_and_type_mismatch() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model,
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let mut invalid_uuid = UserMessage::new("use {{mention:not-a-uuid}}");
    invalid_uuid.mentions = vec![AgentMention {
        id: "not-a-uuid".to_owned(),
        label: "Node".to_owned(),
        source: MentionSource::Asset {
            path: "a.png".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("hello".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(&session, invalid_uuid, RunOptions::new(selection.clone()),)
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let valid_id = "11111111-1111-4111-8111-111111111111".to_owned();
    let mut unknown_marker =
        UserMessage::new("check {{mention:22222222-2222-4222-8222-222222222222}}");
    unknown_marker.mentions = vec![AgentMention {
        id: valid_id.clone(),
        label: "Node".to_owned(),
        source: MentionSource::Asset {
            path: "a.txt".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("hello".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(
                &session,
                unknown_marker,
                RunOptions::new(selection.clone()),
            )
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let mut repeated_marker = UserMessage::new(format!(
        "check {{{{mention:{valid_id}}}}} and {{{{mention:{valid_id}}}}}"
    ));
    repeated_marker.mentions = vec![AgentMention {
        id: valid_id.clone(),
        label: "Node".to_owned(),
        source: MentionSource::Asset {
            path: "a.txt".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("hello".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(
                &session,
                repeated_marker,
                RunOptions::new(selection.clone()),
            )
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let mut unterminated_marker = UserMessage::new(format!("check {{{{mention:{valid_id}}}"));
    unterminated_marker.mentions = vec![AgentMention {
        id: valid_id.clone(),
        label: "Node".to_owned(),
        source: MentionSource::Asset {
            path: "a.txt".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("hello".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(
                &session,
                unterminated_marker,
                RunOptions::new(selection.clone()),
            )
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let duplicate_mention = AgentMention {
        id: valid_id.clone(),
        label: "Node".to_owned(),
        source: MentionSource::Asset {
            path: "a.txt".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("hello".to_owned()),
    };
    let duplicate_ids = UserMessage::new("check").with_mentions(vec![
        duplicate_mention.clone(),
        duplicate_mention,
    ]);
    assert!(matches!(
        runtime
            .send(&session, duplicate_ids, RunOptions::new(selection.clone()))
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let mut type_mismatch = UserMessage::new(format!("check {{{{mention:{valid_id}}}}}"));
    type_mismatch.mentions = vec![AgentMention {
        id: valid_id,
        label: "Count".to_owned(),
        source: MentionSource::Asset {
            path: "count.json".to_owned(),
        },
        data_type: "INT".to_owned(),
        value: Value::String("not-an-int".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(&session, type_mismatch, RunOptions::new(selection))
            .await,
        Err(AgentError::MentionInvalid)
    ));
}

#[tokio::test]
async fn reference_mentions_validate_and_reach_the_model_context() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let id = "88888888-8888-4888-8888-888888888888".to_owned();
    let source = MentionSource::Canvas {
        canvas_id: "canvases/main.json".to_owned(),
        canvas_name: "main".to_owned(),
        node_id: "n1".to_owned(),
        node_name: "林霄".to_owned(),
        output_id: None,
        output_name: None,
    };
    let mut semantic_category = UserMessage::new(format!("看看 {{{{mention:{id}}}}}"));
    semantic_category.mentions = vec![AgentMention {
        id: id.clone(),
        label: "林霄".to_owned(),
        source: source.clone(),
        data_type: "entity".to_owned(),
        value: Value::String("linxiao".to_owned()),
    }];
    assert!(matches!(
        runtime
            .send(&session, semantic_category, RunOptions::new(selection.clone()))
            .await,
        Err(AgentError::MentionInvalid)
    ));

    let mut message = UserMessage::new(format!("看看 {{{{mention:{id}}}}}"));
    message.mentions = vec![AgentMention {
        id,
        label: "林霄".to_owned(),
        source,
        data_type: "REFERENCE".to_owned(),
        value: Value::String("linxiao".to_owned()),
    }];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let texts = collect_text_blocks(&requests[0]);
    let reference_block = texts
        .iter()
        .find(|text| text.contains("<mentions note="))
        .expect("mention reference block");
    assert!(reference_block.contains("\"dataType\":\"REFERENCE\""));
    assert!(reference_block.contains("\"value\":\"linxiao\""));
    assert!(texts.join("\n").contains("@林霄"));
}

#[tokio::test]
async fn template_mention_without_marker_reaches_model_context() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let mut message = UserMessage::new("按模板写一段开场");
    message.mentions = vec![AgentMention {
        id: "66666666-6666-4666-8666-666666666666".to_owned(),
        label: "template:character/profile".to_owned(),
        source: MentionSource::Template {
            id: "character/profile".to_owned(),
            template_kind: "drafting".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String("# 角色\n姓名：林霄".to_owned()),
    }];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let texts = collect_text_blocks(&requests[0]);
    assert!(
        texts
            .iter()
            .any(|text| text.contains("<template id=\"character/profile\" kind=\"drafting\">"))
    );
    assert!(texts.iter().any(|text| text.contains("按模板写一段开场")));
    assert!(!texts.join("\n").contains("{{mention:"));
}

#[tokio::test]
async fn canvas_mention_without_marker_or_text_reaches_model_reference_block() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let mut message = UserMessage::new("");
    message.mentions = vec![AgentMention {
        id: "77777777-7777-4777-8777-777777777777".to_owned(),
        label: "雨夜分镜".to_owned(),
        source: MentionSource::Canvas {
            canvas_id: "canvases/story.json".to_owned(),
            canvas_name: "story".to_owned(),
            node_id: "node-1".to_owned(),
            node_name: "雨夜分镜".to_owned(),
            output_id: None,
            output_name: None,
        },
        data_type: "STRING".to_owned(),
        value: Value::String("雨落在客栈门口".to_owned()),
    }];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let texts = collect_text_blocks(&requests[0]);
    let reference_block = texts
        .iter()
        .find(|text| text.contains("<mentions note="))
        .expect("mention reference block");
    assert!(reference_block.contains("\"label\":\"雨夜分镜\""));
    assert!(reference_block.contains("\"kind\":\"canvas\""));
    assert!(reference_block.contains("\"nodeId\":\"node-1\""));
    assert!(!texts.join("\n").contains("{{mention:"));
}

#[tokio::test]
async fn mention_snapshot_deduplicates_media_and_cleans_up_on_failure() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model,
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments.clone(),
        files.clone(),
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let id1 = "11111111-1111-4111-8111-111111111111".to_owned();
    let id2 = "22222222-2222-4222-8222-222222222222".to_owned();
    let mut message = UserMessage::new(format!(
        "compare {{{{mention:{id1}}}}} and {{{{mention:{id2}}}}}"
    ));
    message.mentions = vec![
        AgentMention {
            id: id1.clone(),
            label: "First".to_owned(),
            source: MentionSource::Asset {
                path: "shared.png".to_owned(),
            },
            data_type: "IMAGE".to_owned(),
            value: json!({"url": "assets/shared.png", "mimeType": "image/png"}),
        },
        AgentMention {
            id: id2.clone(),
            label: "Second".to_owned(),
            source: MentionSource::Asset {
                path: "shared.png".to_owned(),
            },
            data_type: "IMAGE".to_owned(),
            value: json!({"url": "assets/shared.png", "mimeType": "image/png"}),
        },
    ];
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection.clone()))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    assert_eq!(attachments.snapshot_urls(), vec!["assets/shared.png"]);

    attachments.set_fail_snapshot_on("assets/fail.png");
    let id3 = "33333333-3333-4333-8333-333333333333".to_owned();
    let id4 = "44444444-4444-4444-8444-444444444444".to_owned();
    let mut failing = UserMessage::new(format!(
        "check {{{{mention:{id3}}}}} and {{{{mention:{id4}}}}}"
    ));
    failing.mentions = vec![
        AgentMention {
            id: id3,
            label: "Ok".to_owned(),
            source: MentionSource::Asset {
                path: "ok.png".to_owned(),
            },
            data_type: "IMAGE".to_owned(),
            value: json!({"url": "assets/ok.png", "mimeType": "image/png"}),
        },
        AgentMention {
            id: id4,
            label: "Fail".to_owned(),
            source: MentionSource::Asset {
                path: "fail.png".to_owned(),
            },
            data_type: "IMAGE".to_owned(),
            value: json!({"url": "assets/fail.png", "mimeType": "image/png"}),
        },
    ];
    assert_eq!(
        runtime
            .send(&session, failing, RunOptions::new(selection))
            .await
            .err(),
        Some(AgentError::AttachmentInvalid)
    );
    assert!(!files.removed_paths().is_empty());
}

#[tokio::test]
async fn video_attachment_and_mention_project_to_video_block_or_anthropic_fallback() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let openai_selection = default_selection(providers::Protocol::OpenAiCompletions);
    let anthropic_selection = default_selection(providers::Protocol::AnthropicMessages);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert("clip.mp4", vec![0x00, 0x00, 0x00, 0x18]);
    files.insert(
        ".agent/attachments/snap-1.bin",
        vec![0x01, 0x02, 0x03, 0x04],
    );
    files.insert(
        ".agent/attachments/snap-2.bin",
        vec![0x01, 0x02, 0x03, 0x04],
    );

    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: openai_selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let mention_id = "55555555-5555-4555-8555-555555555555".to_owned();
    let mut message = UserMessage::new(format!("watch {{{{mention:{mention_id}}}}}"));
    message.attachments = vec![Attachment::new("clip.mp4", "clip.mp4", "video/mp4")];
    message.mentions = vec![AgentMention {
        id: mention_id.clone(),
        label: "Clip".to_owned(),
        source: MentionSource::Asset {
            path: "mention.mp4".to_owned(),
        },
        data_type: "VIDEO".to_owned(),
        value: json!({"url": "mention.mp4", "mimeType": "video/mp4"}),
    }];

    let SendOutcome::Prepared(run1) = runtime
        .send(&session, message.clone(), RunOptions::new(openai_selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run1.start().unwrap();
    assert_eq!(run1.completion().await, RunOutcome::Completed);

    let SendOutcome::Prepared(run2) = runtime
        .send(&session, message, RunOptions::new(anthropic_selection))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run2.start().unwrap();
    assert_eq!(run2.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let openai_videos = requests[0]
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter(|block| matches!(block, providers::MessageBlock::Video { .. }))
        .count();
    assert_eq!(openai_videos, 2);

    let anthropic_videos = requests[1]
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter(|block| matches!(block, providers::MessageBlock::Video { .. }))
        .count();
    assert_eq!(anthropic_videos, 0);
    let anthropic_texts = collect_text_blocks(&requests[1]);
    assert!(
        anthropic_texts
            .iter()
            .any(|text| text.contains("does not support direct video input"))
    );
}

#[tokio::test]
async fn skill_command_expands_frontmatter_stripped_body_and_preserves_unknown_command() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    files.insert(
        "skills/review/SKILL.md",
        b"---\nname: review\ndescription: code review\n---\nCheck edge cases carefully.".to_vec(),
    );

    let skills = vec![SkillEntry {
        name: "review".to_owned(),
        display_name: "Review".to_owned(),
        description: "code review".to_owned(),
        location: "skills/review/SKILL.md".to_owned(),
        disable_model_invocation: false,
        source: ResourceSource::Project,
    }];
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        skills,
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let SendOutcome::Prepared(run1) = runtime
        .send(
            &session,
            UserMessage::new("/skill:review crates/agent"),
            RunOptions::new(selection.clone()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run1.start().unwrap();
    assert_eq!(run1.completion().await, RunOutcome::Completed);

    let SendOutcome::Prepared(run2) = runtime
        .send(
            &session,
            UserMessage::new("/skill:unknown arg"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run2.start().unwrap();
    assert_eq!(run2.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let first_texts = collect_text_blocks(&requests[0]);
    let expanded = first_texts
        .iter()
        .find(|text| text.contains("<skill name=\"review\" location=\"skills/review/SKILL.md\">"))
        .expect("expected expanded skill block");
    assert!(expanded.contains("Check edge cases carefully."));
    assert!(!expanded.contains("description: code review"));
    assert!(expanded.contains("crates/agent"));

    let second_texts = collect_text_blocks(&requests[1]);
    assert!(second_texts.iter().any(|text| text == "/skill:unknown arg"));
}

#[tokio::test]
async fn unsupported_reasoning_effort_is_rejected_before_model_request() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());

    let runtime = build_runtime(
        model.clone(),
        Arc::new(RejectReasoningResolver {
            reject: providers::ThinkingLevel::Xhigh,
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let selection = default_selection(providers::Protocol::OpenAiCompletions)
        .with_thinking(providers::ThinkingLevel::Xhigh);
    let error = runtime
        .send(
            &session,
            UserMessage::new("think hard"),
            RunOptions::new(selection),
        )
        .await
        .err()
        .expect("expected unsupported reasoning error");
    assert_eq!(error, AgentError::UnsupportedReasoningEffort);
    assert!(model.requests().is_empty());
}

#[tokio::test]
async fn unmarked_error_and_aborted_thinking_only_assistant_messages_are_excluded_from_request() {
    let model = Arc::new(ScriptedModel::new(vec![Ok(vec![
        providers::TextEvent::TextDelta {
            block_id: "b2".to_owned(),
            text: "resumed ok".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ])]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let files = Arc::new(MemoryWorkspaceFiles::default());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        attachments,
        files,
        Vec::new(),
        None,
    );
    let seeded_file = SessionFile::parse("session-thinking-only-error.jsonl").unwrap();
    let jsonl = [
        serde_json::json!({
            "format": "openflow-session",
            "version": 1,
            "id": "11111111-1111-4111-8111-111111111111",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": test_workspace().as_str()
        })
        .to_string(),
        serde_json::json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "timestamp": "2026-01-01T00:00:01.000Z",
            "item": {
                "role": "user",
                "content": "first"
            }
        })
        .to_string(),
        serde_json::json!({
            "id": "33333333-3333-4333-8333-333333333333",
            "timestamp": "2026-01-01T00:00:02.000Z",
            "item": {
                "role": "assistant",
                "content": [{"type": "thinking", "thinking": "partial thought before failure"}],
                "stopReason": "error",
                "errorMessage": "503 Service Unavailable"
            }
        })
        .to_string(),
        serde_json::json!({
            "id": "44444444-4444-4444-8444-444444444444",
            "timestamp": "2026-01-01T00:00:03.000Z",
            "item": {
                "role": "assistant",
                "content": [{"type": "thinking", "thinking": "aborted thought"}],
                "stopReason": "aborted"
            }
        })
        .to_string(),
    ]
    .join("\n")
        + "\n";
    sessions.files.lock().unwrap().insert(
        (
            test_workspace().as_str().to_owned(),
            seeded_file.as_str().to_owned(),
        ),
        (jsonl.into_bytes(), "rev-seeded".to_owned()),
    );
    let reloaded = runtime
        .open_session(test_workspace(), Some(seeded_file))
        .await
        .unwrap();

    let SendOutcome::Prepared(run) = runtime
        .send(
            &reloaded,
            UserMessage::new("continue"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0]
            .messages
            .iter()
            .all(|message| message.role != providers::MessageRole::Assistant),
        "failed and aborted thinking-only assistant messages must not be replayed into the next request"
    );
}

#[tokio::test]
async fn pruned_tool_results_reach_the_model_as_skeletons() {
    let model = Arc::new(ScriptedModel::new(vec![Ok(vec![
        providers::TextEvent::TextDelta {
            block_id: "b3".to_owned(),
            text: "ok".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ])]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        Arc::new(RecordingAttachments::default()),
        Arc::new(MemoryWorkspaceFiles::default()),
        Vec::new(),
        None,
    );
    let seeded_file = SessionFile::parse("session-pruned-tool-result.jsonl").unwrap();
    let tool_id = "44444444-4444-4444-8444-444444444444";
    let jsonl = [
        json!({
            "format": "openflow-session",
            "version": 1,
            "id": "11111111-1111-4111-8111-111111111111",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": test_workspace().as_str()
        })
        .to_string(),
        json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "timestamp": "2026-01-01T00:00:01.000Z",
            "item": {"role": "user", "content": "inspect"}
        })
        .to_string(),
        json!({
            "id": "33333333-3333-4333-8333-333333333333",
            "timestamp": "2026-01-01T00:00:02.000Z",
            "item": {
                "role": "assistant",
                "content": [{"type": "toolCall", "id": "call-1", "name": "exec_command", "arguments": {}}]
            }
        })
        .to_string(),
        json!({
            "id": tool_id,
            "timestamp": "2026-01-01T00:00:03.000Z",
            "item": {
                "role": "toolResult",
                "toolCallId": "call-1",
                "toolName": "exec_command",
                "content": [{"type": "text", "text": "exec_command completed\nSECRET_OUTPUT"}]
            }
        })
        .to_string(),
        json!({
            "id": "55555555-5555-4555-8555-555555555555",
            "timestamp": "2026-01-01T00:00:04.000Z",
            "customType": "openflowToolPrune",
            "data": {"entryIds": [tool_id], "tokens": 900}
        })
        .to_string(),
    ]
    .join("\n")
        + "\n";
    sessions.files.lock().unwrap().insert(
        (
            test_workspace().as_str().to_owned(),
            seeded_file.as_str().to_owned(),
        ),
        (jsonl.into_bytes(), "rev-seeded".to_owned()),
    );
    let reloaded = runtime
        .open_session(test_workspace(), Some(seeded_file))
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &reloaded,
            UserMessage::new("continue"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let dump = format!("{:?}", requests[0].messages);
    assert!(!dump.contains("SECRET_OUTPUT"), "{dump}");
    assert!(dump.contains("continue"));
    let tool = requests[0]
        .messages
        .iter()
        .find(|message| message.role == providers::MessageRole::Tool)
        .expect("tool result message");
    match tool.blocks.as_slice() {
        [providers::MessageBlock::ToolResult {
            id,
            text,
            images,
            failed,
        }] => {
            assert_eq!(id, "call-1");
            assert!(!failed);
            assert!(images.is_empty());
            assert!(text.contains("Tool output pruned"));
            assert!(text.contains("exec_command completed"));
            assert!(text.contains("preserved in the session record"));
        }
        other => panic!("unexpected tool blocks: {other:?}"),
    }
}

#[tokio::test]
async fn session_context_limit_sets_request_output_cap_and_usage_window() {
    let model = Arc::new(ScriptedModel::new(vec![
        Ok(vec![
            providers::TextEvent::TextDelta {
                block_id: "a1".to_owned(),
                text: "first".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ]),
        Ok(vec![
            providers::TextEvent::TextDelta {
                block_id: "a2".to_owned(),
                text: "second".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ]),
    ]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        Arc::new(RecordingAttachments::default()),
        Arc::new(MemoryWorkspaceFiles::default()),
        Vec::new(),
        None,
    );
    let session = runtime
        .open_session(test_workspace(), None)
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection.clone()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    runtime
        .apply(
            &session,
            AgentCommand::SetContextLimit {
                limit: ContextLimit::Custom(16_000),
            },
        )
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    let requests = model.requests();
    assert_eq!(
        requests
            .last()
            .and_then(|request| request.max_output_tokens),
        Some(4_096)
    );
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let usage = snapshot.context_usage.expect("context usage");
    assert_eq!(usage.context_window, 16_000);
    assert_eq!(usage.model_context_window, 100_000);
    assert_eq!(usage.session_context_limit, ContextLimit::Custom(16_000));
    assert_eq!(usage.input_budget, 12_000);
    assert_eq!(usage.compact_at, 10_400);
}

#[tokio::test]
async fn old_tool_outputs_are_pruned_before_compaction() {
    let model = Arc::new(ScriptedModel::new(vec![Ok(vec![
        providers::TextEvent::TextDelta {
            block_id: "b4".to_owned(),
            text: "ok".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ])]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        Arc::new(RecordingAttachments::default()),
        Arc::new(MemoryWorkspaceFiles::default()),
        Vec::new(),
        None,
    );
    let seeded_file = SessionFile::parse("session-prune-on-budget.jsonl").unwrap();
    let tool_id = "66666666-6666-4666-8666-666666666666";
    let huge = format!("huge output\nOLD_TOOL_SECRET {}", "x".repeat(400_000));
    let jsonl = [
        json!({
            "format": "openflow-session",
            "version": 1,
            "id": "11111111-1111-4111-8111-111111111111",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": test_workspace().as_str()
        })
        .to_string(),
        json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "timestamp": "2026-01-01T00:00:01.000Z",
            "item": {"role": "user", "content": "first task"}
        })
        .to_string(),
        json!({
            "id": "33333333-3333-4333-8333-333333333333",
            "timestamp": "2026-01-01T00:00:02.000Z",
            "item": {
                "role": "assistant",
                "content": [{"type": "toolCall", "id": "call-old", "name": "exec_command", "arguments": {}}]
            }
        })
        .to_string(),
        json!({
            "id": tool_id,
            "timestamp": "2026-01-01T00:00:03.000Z",
            "item": {
                "role": "toolResult",
                "toolCallId": "call-old",
                "toolName": "exec_command",
                "content": [{"type": "text", "text": huge}]
            }
        })
        .to_string(),
        json!({
            "id": "44444444-4444-4444-8444-444444444444",
            "timestamp": "2026-01-01T00:00:04.000Z",
            "item": {"role": "assistant", "content": [{"type": "text", "text": "done"}]}
        })
        .to_string(),
        json!({
            "id": "55555555-5555-4555-8555-555555555555",
            "timestamp": "2026-01-01T00:00:05.000Z",
            "item": {"role": "user", "content": "second task"}
        })
        .to_string(),
        json!({
            "id": "77777777-7777-4777-8777-777777777777",
            "timestamp": "2026-01-01T00:00:06.000Z",
            "item": {"role": "assistant", "content": [{"type": "text", "text": "ok"}]}
        })
        .to_string(),
        json!({
            "id": "88888888-8888-4888-8888-888888888888",
            "timestamp": "2026-01-01T00:00:07.000Z",
            "item": {"role": "user", "content": "third task"}
        })
        .to_string(),
    ]
    .join("\n")
        + "\n";
    sessions.files.lock().unwrap().insert(
        (
            test_workspace().as_str().to_owned(),
            seeded_file.as_str().to_owned(),
        ),
        (jsonl.into_bytes(), "rev-seeded".to_owned()),
    );
    let reloaded = runtime
        .open_session(test_workspace(), Some(seeded_file.clone()))
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &reloaded,
            UserMessage::new("continue"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1, "pruning must replace compaction here");
    let dump = format!("{:?}", requests[0].messages);
    assert!(!dump.contains("OLD_TOOL_SECRET"), "request kept the old output");
    assert!(dump.contains("Tool output pruned"));
    assert!(dump.contains("exec_command"));

    let stored = String::from_utf8(sessions.bytes(&test_workspace(), &seeded_file)).unwrap();
    assert!(stored.contains("OLD_TOOL_SECRET"), "original JSONL must stay intact");
    assert!(stored.contains("openflowToolPrune"));
    assert!(stored.contains(tool_id));
}

#[tokio::test]
async fn frozen_project_context_labels_images_with_escaped_matching_ids() {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    let image_id = "cover\"<&";
    attachments
        .published
        .lock()
        .unwrap()
        .insert(image_id.to_owned(), vec![1, 2, 3, 4]);
    let files = Arc::new(MemoryWorkspaceFiles::default());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions,
        attachments,
        files,
        Vec::new(),
        None,
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let frozen = FrozenProjectContext::default().with_images(vec![ImageReference {
        id: image_id.to_owned(),
        path: "attachments/cover.png".to_owned(),
        source_path: "cover.png".to_owned(),
        mime_type: "image/png".to_owned(),
        bytes: 4,
        note: None,
    }]);
    let SendOutcome::Prepared(run) = runtime
        .send_with_context(
            &session,
            UserMessage::new("inspect"),
            RunOptions::new(selection),
            Some(frozen),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    let user = requests[0]
        .messages
        .iter()
        .find(|message| {
            message
                .blocks
                .iter()
                .any(|block| matches!(block, providers::MessageBlock::Image { .. }))
        })
        .expect("user message with frozen image");
    let label = "<image image_id=\"cover&quot;&lt;&amp;\"/>";
    let label_index = user
        .blocks
        .iter()
        .position(|block| matches!(block, providers::MessageBlock::Text(text) if text.as_str() == label))
        .expect("escaped image label");
    assert!(matches!(
        user.blocks.get(label_index + 1),
        Some(providers::MessageBlock::Image { .. })
    ));
}

fn seeded_image_tool_session(tool_name: &str, offloaded: Option<&str>) -> String {
    let mut lines = vec![
        json!({
            "format": "openflow-session",
            "version": 1,
            "id": "11111111-1111-4111-8111-111111111111",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": test_workspace().as_str()
        })
        .to_string(),
        json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "timestamp": "2026-01-01T00:00:01.000Z",
            "item": {"role": "user", "content": "inspect frames"}
        })
        .to_string(),
        json!({
            "id": "33333333-3333-4333-8333-333333333333",
            "timestamp": "2026-01-01T00:00:02.000Z",
            "item": {
                "role": "assistant",
                "content": [{"type": "toolCall", "id": "call-view", "name": tool_name, "arguments": {}}]
            }
        })
        .to_string(),
    ];
    let mut content = vec![json!({
        "type": "text",
        "text": "Read 3 selected images in order: 1 first, 2 second, 3 third."
    })];
    let mut attachments = Vec::new();
    for id in ["image-1", "image-2", "image-3"] {
        let reference = json!({
            "id": id,
            "path": format!(".agent/attachments/{id}.png"),
            "sourcePath": format!("{id}.png"),
            "mimeType": "image/png",
            "bytes": 3,
            "note": null
        });
        content.push(json!({
            "type": "text",
            "text": format!("[图片附件：{id}]"),
            "openflowImage": reference.clone()
        }));
        attachments.push((id, reference));
    }
    lines.push(
        json!({
            "id": "44444444-4444-4444-8444-444444444444",
            "timestamp": "2026-01-01T00:00:03.000Z",
            "item": {
                "role": "toolResult",
                "toolCallId": "call-view",
                "toolName": tool_name,
                "isError": false,
                "content": content
            }
        })
        .to_string(),
    );
    for (index, (_, reference)) in attachments.into_iter().enumerate() {
        lines.push(
            json!({
                "id": format!("66000000-0000-4000-8000-00000000000{index}"),
                "timestamp": "2026-01-01T00:00:03.000Z",
                "customType": "openflowImageAttachment",
                "data": reference
            })
            .to_string(),
        );
    }
    if let Some(id) = offloaded {
        lines.push(
            json!({
                "id": "55555555-5555-4555-8555-555555555555",
                "timestamp": "2026-01-01T00:00:04.000Z",
                "customType": "openflowImageOffload",
                "data": {"images": [id], "thinking": []}
            })
            .to_string(),
        );
    }
    lines.join("\n") + "\n"
}

async fn seeded_image_tool_request(
    tool_name: &str,
    offloaded: Option<&str>,
) -> (Vec<providers::TextRequest>, usize) {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let attachments = Arc::new(RecordingAttachments::default());
    for id in ["image-1", "image-2", "image-3"] {
        attachments
            .published
            .lock()
            .unwrap()
            .insert(id.to_owned(), vec![1, 2, 3]);
    }
    let files = Arc::new(MemoryWorkspaceFiles::default());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        attachments.clone(),
        files,
        Vec::new(),
        None,
    );
    let seeded_file = SessionFile::parse(&format!(
        "session-{tool_name}-{}.jsonl",
        offloaded.unwrap_or("visible")
    ))
    .unwrap();
    sessions.files.lock().unwrap().insert(
        (
            test_workspace().as_str().to_owned(),
            seeded_file.as_str().to_owned(),
        ),
        (
            seeded_image_tool_session(tool_name, offloaded).into_bytes(),
            "rev-seeded".to_owned(),
        ),
    );
    let session = runtime
        .open_session(test_workspace(), Some(seeded_file))
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("continue"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    (requests, attachments.read_count())
}

fn tool_result_message(request: &providers::TextRequest) -> &providers::Message {
    request
        .messages
        .iter()
        .find(|message| message.role == providers::MessageRole::Tool)
        .expect("tool result message")
}

#[tokio::test]
async fn view_reference_partial_offload_suppresses_ambiguous_images_with_reread_note() {
    let (requests, reads) = seeded_image_tool_request("view_reference", Some("image-2")).await;
    match tool_result_message(&requests[0]).blocks.as_slice() {
        [providers::MessageBlock::ToolResult { text, images, .. }] => {
            assert!(images.is_empty(), "ambiguous partial set must be suppressed");
            assert!(text.contains("Some view_reference images were removed"));
            assert!(text.contains("Call view_reference again"));
            assert!(text.contains("unambiguous"));
        }
        other => panic!("unexpected tool blocks: {other:?}"),
    }
    assert_eq!(reads, 0);
}

#[tokio::test]
async fn view_reference_suffix_offload_keeps_unambiguous_prefix_images() {
    let (requests, reads) = seeded_image_tool_request("view_reference", Some("image-3")).await;
    match tool_result_message(&requests[0]).blocks.as_slice() {
        [providers::MessageBlock::ToolResult { text, images, .. }] => {
            assert_eq!(images.len(), 2);
            assert!(!text.contains("Some view_reference images were removed"));
            assert!(text.contains("[Image removed from this model context:"));
        }
        other => panic!("unexpected tool blocks: {other:?}"),
    }
    assert_eq!(reads, 2);
}

#[tokio::test]
async fn non_view_reference_tool_offload_is_not_rewritten_as_reread() {
    let (requests, reads) = seeded_image_tool_request("generate_image", Some("image-2")).await;
    match tool_result_message(&requests[0]).blocks.as_slice() {
        [providers::MessageBlock::ToolResult { text, images, .. }] => {
            assert_eq!(images.len(), 2);
            assert!(!text.contains("Some generate_image images were removed"));
            assert!(!text.contains("Call generate_image again"));
            assert!(text.contains("[Image removed from this model context:"));
        }
        other => panic!("unexpected tool blocks: {other:?}"),
    }
    assert_eq!(reads, 2);
}

#[tokio::test]
async fn view_reference_visible_images_are_not_suppressed_or_reread() {
    let (requests, reads) = seeded_image_tool_request("view_reference", None).await;
    match tool_result_message(&requests[0]).blocks.as_slice() {
        [providers::MessageBlock::ToolResult { text, images, .. }] => {
            assert_eq!(images.len(), 3);
            assert!(!text.contains("were removed"));
            assert!(!text.contains("Call view_reference again"));
        }
        other => panic!("unexpected tool blocks: {other:?}"),
    }
    assert_eq!(reads, 3);
}

async fn request_from_seeded_entries(
    entries: Vec<Value>,
    attachments: RecordingAttachments,
    max_request_image_bytes: Option<u64>,
) -> providers::TextRequest {
    let model = Arc::new(ScriptedModel::new(vec![]));
    let selection = default_selection(providers::Protocol::OpenAiCompletions);
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection.clone(),
        }),
        sessions.clone(),
        Arc::new(attachments),
        Arc::new(MemoryWorkspaceFiles::default()),
        Vec::new(),
        max_request_image_bytes,
    );
    let mut lines = vec![json!({
        "format": "openflow-session",
        "version": 1,
        "id": "11111111-1111-4111-8111-111111111111",
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": test_workspace().as_str()
    })];
    lines.extend(entries);
    let stored = lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let seeded_file = SessionFile::parse("session-seeded-entries.jsonl").unwrap();
    sessions.files.lock().unwrap().insert(
        (
            test_workspace().as_str().to_owned(),
            seeded_file.as_str().to_owned(),
        ),
        (stored.into_bytes(), "rev-seeded".to_owned()),
    );
    let session = runtime
        .open_session(test_workspace(), Some(seeded_file))
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("continue"),
            RunOptions::new(selection),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);
    let mut requests = model.requests();
    assert_eq!(requests.len(), 1);
    requests.remove(0)
}

fn seeded_message(index: usize, item: Value) -> Value {
    json!({
        "id": format!("22222222-2222-4222-8222-{index:012}"),
        "timestamp": "2026-01-01T00:00:01.000Z",
        "item": item
    })
}

fn seeded_custom(index: usize, custom_type: &str, data: Value) -> Value {
    json!({
        "id": format!("22222222-2222-4222-8222-{index:012}"),
        "timestamp": "2026-01-01T00:00:01.000Z",
        "customType": custom_type,
        "data": data
    })
}

fn seeded_tool_calls(index: usize, call_ids: &[&str]) -> Value {
    let calls = call_ids
        .iter()
        .map(|id| json!({"type": "toolCall", "id": id, "name": "spawn_agent", "arguments": {}}))
        .collect::<Vec<_>>();
    seeded_message(index, json!({"role": "assistant", "content": calls}))
}

fn seeded_tool_result(index: usize, call_id: &str) -> Value {
    seeded_message(
        index,
        json!({
            "role": "toolResult",
            "toolCallId": call_id,
            "toolName": "spawn_agent",
            "isError": false,
            "content": format!("result {call_id}")
        }),
    )
}

fn tool_batch_outline(request: &providers::TextRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .map(|block| match block {
            providers::MessageBlock::Text(text) => text.clone(),
            providers::MessageBlock::ToolCall { id, .. } => format!("call {id}"),
            providers::MessageBlock::ToolResult { id, text, .. } => {
                if text == &format!("result {id}") {
                    text.clone()
                } else {
                    format!("missing {id}")
                }
            }
            other => panic!("unexpected block: {other:?}"),
        })
        .collect()
}

#[tokio::test]
async fn custom_messages_inside_a_tool_batch_follow_its_results() {
    let report = |index, content: &str| {
        seeded_custom(
            index,
            "subAgentReport",
            json!({"content": content, "display": true}),
        )
    };
    let request = request_from_seeded_entries(
        vec![
            seeded_message(1, json!({"role": "user", "content": "delegate"})),
            seeded_tool_calls(2, &["c1"]),
            report(3, "first report"),
            seeded_tool_result(4, "c1"),
        ],
        RecordingAttachments::default(),
        None,
    )
    .await;
    assert_eq!(
        tool_batch_outline(&request),
        ["delegate", "call c1", "result c1", "first report", "continue"]
    );

    let request = request_from_seeded_entries(
        vec![
            seeded_message(1, json!({"role": "user", "content": "delegate"})),
            seeded_tool_calls(2, &["c1", "c2", "c3"]),
            report(3, "first report"),
            seeded_tool_result(4, "c1"),
            report(5, "second report"),
            seeded_tool_result(6, "c2"),
            report(7, "third report"),
        ],
        RecordingAttachments::default(),
        None,
    )
    .await;
    assert_eq!(
        tool_batch_outline(&request),
        [
            "delegate",
            "call c1",
            "call c2",
            "call c3",
            "result c1",
            "result c2",
            "missing c3",
            "first report",
            "second report",
            "third report",
            "continue",
        ]
    );
}

#[tokio::test]
async fn image_mention_sends_its_snapshot_and_can_be_offloaded() {
    let mention_id = "33333333-3333-4333-8333-333333333333";
    let user = seeded_message(1, json!({"role": "user", "content": "inspect"}));
    let image_id = format!("mention:{}:{mention_id}", user["id"].as_str().unwrap());
    let snapshot = ".openflow/attachments/hero.png";
    let entries = vec![
        user,
        seeded_custom(
            2,
            "openflowUserMessage",
            json!({
                "messageId": "22222222-2222-4222-8222-000000000001",
                "content": "inspect",
                "mentions": [AgentMention {
                    id: mention_id.to_owned(),
                    label: "Hero".to_owned(),
                    source: MentionSource::Asset {
                        path: "hero.png".to_owned(),
                    },
                    data_type: "IMAGE".to_owned(),
                    value: json!({"url": snapshot, "mimeType": "image/png"}),
                }]
            }),
        ),
    ];
    let attachments = RecordingAttachments::default();
    attachments
        .published
        .lock()
        .unwrap()
        .insert(image_id, vec![1, 2, 3]);
    let image_bytes = |request: &providers::TextRequest| {
        request
            .messages
            .iter()
            .flat_map(|message| message.blocks.iter())
            .filter_map(|block| match block {
                providers::MessageBlock::Image { input } => match &input.source {
                    providers::MediaInputSource::Bytes(bytes) => Some(bytes.to_vec()),
                    other => panic!("unexpected image source: {other:?}"),
                },
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let sent = request_from_seeded_entries(entries.clone(), attachments.clone(), None).await;
    assert_eq!(image_bytes(&sent), vec![vec![1, 2, 3]]);

    let offloaded = request_from_seeded_entries(entries.clone(), attachments, Some(1)).await;
    assert!(image_bytes(&offloaded).is_empty());
    assert!(collect_text_blocks(&offloaded).iter().any(|text| {
        text == &format!("[Image removed from this model context: {snapshot}]")
    }));

    let unavailable =
        request_from_seeded_entries(entries, RecordingAttachments::default(), None).await;
    assert!(image_bytes(&unavailable).is_empty());
    assert!(
        collect_text_blocks(&unavailable)
            .iter()
            .any(|text| text.contains("image unavailable") && text.contains(snapshot))
    );
}
