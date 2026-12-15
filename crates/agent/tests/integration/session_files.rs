use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent::*;
use serde_json::{Value, json};

#[derive(Clone)]
struct FileState {
    bytes: Vec<u8>,
    revision: u64,
    modified_ms: i64,
}

#[derive(Default)]
struct Counters {
    loads: AtomicUsize,
    creates: AtomicUsize,
    replaces: AtomicUsize,
    writes: AtomicUsize,
    conflicts: AtomicUsize,
}

struct FakeSessions {
    files: Mutex<HashMap<(String, String), FileState>>,
    unreadable: HashSet<String>,
    counters: Arc<Counters>,
}

impl FakeSessions {
    fn new(counters: Arc<Counters>) -> Self {
        Self {
            files: Mutex::new(HashMap::new()),
            unreadable: HashSet::new(),
            counters,
        }
    }

    fn insert(&self, workspace: &WorkspaceId, file: &str, bytes: Vec<u8>, revision: u64) {
        self.files.lock().unwrap().insert(
            (workspace.as_str().to_owned(), file.to_owned()),
            FileState {
                bytes,
                revision,
                modified_ms: 1_700_000_000_000 + revision as i64,
            },
        );
    }

    fn mark_unreadable(&mut self, file: &str) {
        self.unreadable.insert(file.to_owned());
    }

    fn bytes(&self, workspace: &WorkspaceId, file: &str) -> Vec<u8> {
        self.files
            .lock()
            .unwrap()
            .get(&(workspace.as_str().to_owned(), file.to_owned()))
            .map(|state| state.bytes.clone())
            .unwrap_or_default()
    }

    fn remove(&self, workspace: &WorkspaceId, file: &str) {
        self.files
            .lock()
            .unwrap()
            .remove(&(workspace.as_str().to_owned(), file.to_owned()));
    }

    fn contains(&self, workspace: &WorkspaceId, file: &str) -> bool {
        self.files
            .lock()
            .unwrap()
            .contains_key(&(workspace.as_str().to_owned(), file.to_owned()))
    }

    fn set_revision(&self, workspace: &WorkspaceId, file: &str, revision: u64) {
        if let Some(state) = self
            .files
            .lock()
            .unwrap()
            .get_mut(&(workspace.as_str().to_owned(), file.to_owned()))
        {
            state.revision = revision;
            state.modified_ms += 1;
        }
    }

    fn revision(&self, workspace: &WorkspaceId, file: &str) -> u64 {
        self.files
            .lock()
            .unwrap()
            .get(&(workspace.as_str().to_owned(), file.to_owned()))
            .map(|state| state.revision)
            .unwrap_or(0)
    }
}

impl SessionStore for FakeSessions {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        let files = self.files.lock().unwrap();
        let mut listings = Vec::new();
        for ((root, name), state) in files.iter() {
            if root != workspace.as_str() {
                continue;
            }
            let Ok(file) = SessionFile::parse(name) else {
                continue;
            };
            listings.push(SessionListing::new(
                file,
                SessionRevision::from_host(format!("rev-{}", state.revision)),
                state.modified_ms,
                state.bytes.len() as u64,
            ));
        }
        Box::pin(async move { Ok(listings) })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        self.counters.loads.fetch_add(1, Ordering::SeqCst);
        let unreadable = self.unreadable.contains(file.as_str());
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        let stored = self.files.lock().unwrap().get(&key).cloned();
        Box::pin(async move {
            if unreadable {
                return Err(AgentError::SessionStoreIo);
            }
            let state = stored.ok_or(AgentError::SessionNotFound)?;
            Ok(StoredSession {
                bytes: state.bytes,
                revision: SessionRevision::from_host(format!("rev-{}", state.revision)),
            })
        })
    }

    #[expect(
        clippy::map_entry,
        reason = "the fixture keeps the conflicting create path explicit"
    )]
    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        self.counters.creates.fetch_add(1, Ordering::SeqCst);
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        let result = {
            let mut files = self.files.lock().unwrap();
            if files.contains_key(&key) {
                Err(AgentError::SessionWriteConflict)
            } else {
                files.insert(
                    key,
                    FileState {
                        bytes,
                        revision: 1,
                        modified_ms: 1_700_000_000_001,
                    },
                );
                Ok(SessionRevision::from_host("rev-1"))
            }
        };
        Box::pin(async move { result })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        self.counters.replaces.fetch_add(1, Ordering::SeqCst);
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        let result = {
            let mut files = self.files.lock().unwrap();
            match files.get_mut(&key) {
                None => Err(AgentError::SessionNotFound),
                Some(state) => {
                    if expected.as_str() != format!("rev-{}", state.revision) {
                        self.counters.conflicts.fetch_add(1, Ordering::SeqCst);
                        Err(AgentError::SessionWriteConflict)
                    } else {
                        state.bytes = bytes;
                        state.revision += 1;
                        state.modified_ms += 1;
                        self.counters.writes.fetch_add(1, Ordering::SeqCst);
                        Ok(SessionRevision::from_host(format!(
                            "rev-{}",
                            state.revision
                        )))
                    }
                }
            }
        };
        Box::pin(async move { result })
    }
}

struct NoAttachments;

impl AttachmentStore for NoAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move { Ok(source) })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        _reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        _image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }
}

struct NoQuestions;

impl QuestionSink for NoQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async { Err(AgentError::QuestionInvalid) })
    }
}

struct NoSkills;

impl SkillCatalog for NoSkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async { Ok(PromptResources::default()) })
    }
}

struct NoTeams;

impl TeamCatalog for NoTeams {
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

struct NoResolver;

impl ModelResolver for NoResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async { Err(AgentError::ModelUnavailable) })
    }
}

struct NoRemoteTeams;

impl RemoteTeamPort for NoRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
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

struct NoAdmission;

impl RunAdmission for NoAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct NoAutomations;

struct NoLease;

impl AutomationStore for NoAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Ok(Box::new(NoLease) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        Box::pin(async {
            Ok(AutomationSnapshot {
                bytes: None,
                revision: AutomationRevision::from_host("0"),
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

impl AutomationLease for NoLease {
    fn replace<'lease>(
        &'lease self,
        _expected: &'lease AutomationRevision,
        _bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async { Ok(AutomationRevision::from_host("1")) })
    }
}

struct FixedClock;

impl Clock for FixedClock {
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

struct NoModel;

impl ModelStream for NoModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        Box::pin(async {
            let events: ModelEvents = Box::pin(futures::stream::iter(vec![Ok(
                providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                },
            )]));
            Ok(events)
        })
    }
}

fn runtime(sessions: Arc<FakeSessions>) -> AgentRuntime {
    AgentRuntime::new(
        AgentDependencies::new(
            Arc::new(NoModel),
            Arc::new(NoResolver),
            sessions,
            Arc::new(NoAttachments),
            Arc::new(NoQuestions),
            Arc::new(NoSkills),
            Arc::new(NoTeams),
            Arc::new(NoRemoteTeams),
            Arc::new(NoAdmission),
            Arc::new(NoAutomations),
            Arc::new(FixedClock),
            Arc::new(NoTools),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        }),
    )
    .unwrap()
}

fn selection() -> ModelSelection {
    ModelSelection::new(
        "fixture",
        providers::Protocol::OpenAiResponses,
        "fixture-model",
        100_000,
        4_000,
    )
    .with_connection_revision("fixture-revision")
}

fn header(id: &str, cwd: &str, parent: Option<&str>) -> String {
    let mut value = json!({
        "format": "openflow-session",
        "version": 1,
        "id": id,
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": cwd,
    });
    if let Some(parent) = parent {
        value["parentSession"] = json!(parent);
    }
    value.to_string()
}

fn future_header(id: &str, cwd: &str) -> String {
    json!({
        "format": "openflow-session",
        "version": 2,
        "id": id,
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": cwd,
    })
    .to_string()
}

fn item(id: &str, role: &str, content: &str) -> String {
    json!({
        "id": id,
        "timestamp": "2026-01-01T00:00:01.000Z",
        "item": {"role": role, "content": content},
    })
    .to_string()
}

fn item_map(id: &str, item: Value) -> String {
    json!({
        "id": id,
        "timestamp": "2026-01-01T00:00:01.000Z",
        "item": item,
    })
    .to_string()
}

fn custom(id: &str, custom_type: &str, data: Value) -> String {
    json!({
        "id": id,
        "timestamp": "2026-01-01T00:00:01.000Z",
        "customType": custom_type,
        "data": data,
    })
    .to_string()
}

fn compaction(id: &str, replacement: Value, tokens_before: u64) -> String {
    json!({
        "id": id,
        "timestamp": "2026-01-01T00:00:01.000Z",
        "replacement": replacement,
        "tokensBefore": tokens_before,
    })
    .to_string()
}

fn session_bytes(lines: &[String]) -> Vec<u8> {
    let mut output = lines.join("\n");
    output.push('\n');
    output.into_bytes()
}

fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn records(bytes: &[u8]) -> Vec<Value> {
    lines(bytes)
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn custom_records(records: &[Value], custom_type: &str) -> Vec<Value> {
    records
        .iter()
        .filter(|record| record["customType"] == json!(custom_type))
        .cloned()
        .collect()
}

#[tokio::test]
async fn damaged_session_files_are_listed_read_only_and_foreign_files_are_ignored() {
    let workspace = WorkspaceId::parse("/tmp/agent-session-files-test").unwrap();
    let cwd = workspace.as_str();
    let counters = Arc::new(Counters::default());
    let mut sessions = FakeSessions::new(counters.clone());
    sessions.insert(
        &workspace,
        "good-one.jsonl",
        session_bytes(&[
            header("good-one", cwd, None),
            item("a", "user", "hello"),
            item("b", "assistant", "hi"),
        ]),
        1,
    );
    sessions.insert(
        &workspace,
        "good-two.jsonl",
        session_bytes(&[header("good-two", cwd, None), item("c", "user", "second")]),
        1,
    );
    let truncated = session_bytes(&[
        header("truncated", cwd, None),
        item("e", "user", "kept"),
        "{\"id\":\"d\",\"timestamp\":".to_owned(),
    ]);
    sessions.insert(&workspace, "truncated.jsonl", truncated.clone(), 1);
    sessions.insert(
        &workspace,
        "bad-json.jsonl",
        session_bytes(&[
            header("bad-json", cwd, None),
            item("f", "user", "before"),
            "{not json}".to_owned(),
        ]),
        1,
    );
    sessions.insert(
        &workspace,
        "duplicate-id.jsonl",
        session_bytes(&[
            header("duplicate-id", cwd, None),
            item("g", "user", "first"),
            item("g", "assistant", "again"),
        ]),
        1,
    );
    sessions.insert(
        &workspace,
        "future.jsonl",
        session_bytes(&[future_header("future", cwd), item("h", "user", "future")]),
        1,
    );
    let pi = include_bytes!("../fixtures/sessions/pi-tree-v3.jsonl").to_vec();
    sessions.insert(&workspace, "pi.jsonl", pi.clone(), 1);
    sessions.insert(
        &workspace,
        "no-header.jsonl",
        session_bytes(&[item("k", "user", "headerless")]),
        1,
    );
    sessions.insert(
        &workspace,
        "unreadable.jsonl",
        session_bytes(&[header("unreadable", cwd, None), item("i", "user", "hidden")]),
        1,
    );
    sessions.insert(
        &workspace,
        "unknown.jsonl",
        session_bytes(&[
            header("unknown", cwd, None),
            json!({
                "id": "future-1",
                "timestamp": "2026-01-01T00:00:01.000Z",
                "futureKind": {"nested": [1, 2]},
            })
            .to_string(),
            item("j", "user", "unknown hello"),
        ]),
        1,
    );
    sessions.insert(
        &workspace,
        "child.jsonl",
        session_bytes(&[
            header("child", cwd, Some("good-one.jsonl")),
            item("l", "user", "child"),
        ]),
        1,
    );
    sessions.insert(
        &workspace,
        "child-path.jsonl",
        session_bytes(&[
            header("child-path", cwd, Some("/tmp/other/child.jsonl")),
            item("m", "user", "child path"),
        ]),
        1,
    );
    sessions.mark_unreadable("unreadable.jsonl");
    let sessions = Arc::new(sessions);
    let runtime = runtime(sessions.clone());

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(listed.len(), 11);
    let first_loads = counters.loads.load(Ordering::SeqCst);
    assert_eq!(first_loads, 12);

    let by_file = |name: &str| {
        listed
            .iter()
            .find(|summary| summary.file.as_str() == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert!(!by_file("good-one.jsonl").readonly);
    assert_eq!(by_file("good-one.jsonl").message_count, 2);
    assert_eq!(by_file("good-one.jsonl").name.as_deref(), Some("hello"));
    assert!(!by_file("good-two.jsonl").readonly);
    let truncated_summary = by_file("truncated.jsonl");
    assert!(truncated_summary.readonly);
    assert_eq!(truncated_summary.name.as_deref(), Some("kept"));
    assert_eq!(truncated_summary.message_count, 1);
    let bad_json = by_file("bad-json.jsonl");
    assert!(bad_json.readonly);
    assert_eq!(bad_json.name.as_deref(), Some("before"));
    assert!(by_file("duplicate-id.jsonl").readonly);
    let future = by_file("future.jsonl");
    assert!(future.readonly);
    assert!(future.name.is_none());
    let unreadable = by_file("unreadable.jsonl");
    assert!(unreadable.readonly);
    assert_eq!(
        unreadable.session_id,
        types::SessionId::parse("unreadable").unwrap()
    );
    let no_header = by_file("no-header.jsonl");
    assert!(no_header.readonly);
    assert!(no_header.name.is_none());
    assert!(!by_file("unknown.jsonl").readonly);
    assert_eq!(by_file("unknown.jsonl").message_count, 1);
    assert_eq!(by_file("child.jsonl").message_count, 1);
    assert!(by_file("child.jsonl").parent_file.is_none());
    assert_eq!(by_file("child-path.jsonl").message_count, 1);
    assert!(by_file("child-path.jsonl").parent_file.is_none());
    assert!(
        listed
            .iter()
            .all(|summary| summary.file.as_str() != "pi.jsonl")
    );

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    let second_loads = counters.loads.load(Ordering::SeqCst);
    assert_eq!(second_loads, first_loads + 1);
    assert_eq!(listed.len(), 11);

    sessions.set_revision(&workspace, "good-one.jsonl", 2);
    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(counters.loads.load(Ordering::SeqCst), second_loads + 2);
    assert_eq!(listed.len(), 11);

    assert_eq!(sessions.bytes(&workspace, "truncated.jsonl"), truncated);
    assert_eq!(sessions.bytes(&workspace, "pi.jsonl"), pi);
    assert_eq!(counters.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn empty_draft_session_stays_in_memory_until_the_first_message() {
    let workspace = WorkspaceId::parse("/tmp/agent-empty-session-test").unwrap();
    let counters = Arc::new(Counters::default());
    let sessions = Arc::new(FakeSessions::new(counters.clone()));
    let runtime = runtime(sessions.clone());

    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    assert!(!sessions.contains(&workspace, session.file().as_str()));
    assert_eq!(counters.creates.load(Ordering::SeqCst), 0);
    assert_eq!(counters.writes.load(Ordering::SeqCst), 0);
    assert!(runtime.list_sessions(&workspace).await.unwrap().is_empty());
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.messages.is_empty());
    assert!(snapshot.name.is_none());
    assert!(!snapshot.readonly);

    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("first message"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    assert_eq!(counters.creates.load(Ordering::SeqCst), 1);
    let bytes = sessions.bytes(&workspace, session.file().as_str());
    let records = records(&bytes);
    assert_eq!(records[0]["format"], json!("openflow-session"));
    assert_eq!(records[0]["version"], json!(1));
    assert_eq!(records[0]["cwd"], json!(workspace.as_str()));
    assert_eq!(records[0]["id"], json!(session.session_id().as_str()));
    assert!(records[0].get("type").is_none());
    assert!(
        records
            .iter()
            .any(|record| record["item"]["role"] == json!("user"))
    );
}

#[tokio::test]
async fn runtime_appends_items_and_custom_metadata() {
    let workspace = WorkspaceId::parse("/tmp/agent-append-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let runtime = runtime(sessions.clone());
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();

    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("hello"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    let outcome = run.completion().await;
    assert!(matches!(outcome, RunOutcome::Completed));

    let bytes = sessions.bytes(&workspace, session.file().as_str());
    let records = records(&bytes);
    assert!(records.iter().all(|record| record.get("type").is_none()));
    let item = records
        .iter()
        .find(|record| record["item"]["role"] == json!("user"))
        .expect("user item");
    assert_eq!(item["item"]["content"], json!("hello"));
    let metadata = custom_records(&records, "openflowUserMessage");
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0]["data"]["messageId"], item["id"]);
    assert_eq!(metadata[0]["data"]["content"], json!("hello"));
    let ids: HashSet<&str> = records
        .iter()
        .filter_map(|record| record["id"].as_str())
        .collect();
    assert_eq!(ids.len(), records.len());

    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 1);
    assert_eq!(snapshot.messages[0].entry_id, item["id"].as_str().unwrap());
    assert_eq!(snapshot.messages[0].content, "hello");
}

#[tokio::test]
async fn rename_preserves_unknown_records_and_fields() {
    let workspace = WorkspaceId::parse("/tmp/agent-preserve-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let header = json!({
        "format": "openflow-session",
        "version": 1,
        "id": "preserve",
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": workspace.as_str(),
        "futureHeader": {"x": 1},
    })
    .to_string();
    let unknown = json!({
        "id": "future-1",
        "timestamp": "2026-01-01T00:00:01.000Z",
        "futureKind": {"nested": [1, 2]},
        "extra": true,
    })
    .to_string();
    let item = json!({
        "id": "a",
        "timestamp": "2026-01-01T00:00:02.000Z",
        "item": {"role": "user", "content": "hello", "futureItem": 7},
        "futureTop": "keep",
    })
    .to_string();
    let original = session_bytes(&[header.clone(), unknown.clone(), item.clone()]);
    sessions.insert(&workspace, "preserve.jsonl", original.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("preserve.jsonl").unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(sessions.bytes(&workspace, "preserve.jsonl"), original);

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: None,
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(snapshot) = outcome else {
        panic!("expected session change");
    };
    assert_eq!(snapshot.name.as_deref(), Some("Renamed"));

    let after = sessions.bytes(&workspace, "preserve.jsonl");
    let before_lines = lines(&original);
    let after_lines = lines(&after);
    assert_eq!(after_lines.len(), before_lines.len() + 1);
    assert_eq!(&after_lines[..3], &before_lines[..]);
    let rename: Value = serde_json::from_str(after_lines.last().unwrap()).unwrap();
    assert_eq!(rename["customType"], json!("session_info"));
    assert_eq!(rename["data"]["name"], json!("Renamed"));
}

#[tokio::test]
async fn revision_conflicts_keep_original_bytes() {
    let workspace = WorkspaceId::parse("/tmp/agent-conflict-session-test").unwrap();
    let counters = Arc::new(Counters::default());
    let sessions = Arc::new(FakeSessions::new(counters.clone()));
    let original = session_bytes(&[
        header("conflict", workspace.as_str(), None),
        item("a", "user", "hello"),
    ]);
    sessions.insert(&workspace, "conflict.jsonl", original.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("conflict.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let conflict = runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: Some(SessionRevision::from_host("rev-0")),
            },
        )
        .await;
    assert_eq!(conflict.err(), Some(AgentError::SessionWriteConflict));
    assert_eq!(sessions.bytes(&workspace, "conflict.jsonl"), original);
    assert_eq!(counters.writes.load(Ordering::SeqCst), 0);

    let direct = SessionStore::replace(
        sessions.as_ref(),
        workspace.clone(),
        SessionFile::parse("conflict.jsonl").unwrap(),
        SessionRevision::from_host("rev-0"),
        b"replaced".to_vec(),
    )
    .await;
    assert_eq!(direct.err(), Some(AgentError::SessionWriteConflict));
    assert_eq!(counters.conflicts.load(Ordering::SeqCst), 1);
    assert_eq!(sessions.bytes(&workspace, "conflict.jsonl"), original);

    runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: Some(SessionRevision::from_host("rev-1")),
            },
        )
        .await
        .unwrap();
    assert_eq!(counters.writes.load(Ordering::SeqCst), 1);
    let after = records(&sessions.bytes(&workspace, "conflict.jsonl"));
    assert_eq!(after.last().unwrap()["data"]["name"], json!("Renamed"));
}

#[tokio::test]
async fn branch_writes_a_new_file_with_parent_and_without_controls() {
    let workspace = WorkspaceId::parse("/tmp/agent-branch-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let source = session_bytes(&[
        header(
            "11111111-1111-4111-8111-111111111111",
            workspace.as_str(),
            None,
        ),
        item("user-a", "user", "hello"),
        item("asst-a", "assistant", "hi"),
        custom("del-1", "openflowDeleted", json!({"entryIds": ["ghost"]})),
        custom(
            "retry-1",
            "openflowRetriedMessage",
            json!({"messageId": "ghost"}),
        ),
        item("user-b", "user", "next"),
        item("asst-b", "assistant", "next reply"),
    ]);
    sessions.insert(&workspace, "source.jsonl", source.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::Branch {
                entry_id: Some("user-b".to_owned()),
                reply_to: None,
            },
        )
        .await
        .unwrap();
    let CommandOutcome::Branched(branch) = outcome else {
        panic!("expected branch");
    };
    assert_ne!(branch.file().as_str(), "source.jsonl");
    assert_eq!(sessions.bytes(&workspace, "source.jsonl"), source);
    let bytes = sessions.bytes(&workspace, branch.file().as_str());
    let records = records(&bytes);
    assert_eq!(
        records[0]["parentSession"],
        json!("11111111-1111-4111-8111-111111111111")
    );
    assert_ne!(
        records[0]["id"],
        json!("11111111-1111-4111-8111-111111111111")
    );
    let names: Vec<&str> = records
        .iter()
        .filter(|record| record["customType"] == json!("session_info"))
        .filter_map(|record| record["data"]["name"].as_str())
        .collect();
    assert_eq!(names, vec!["hello · 分支"]);
    for control in [
        "openflowDeleted",
        "openflowRetriedMessage",
        "openflowSubAgent",
        "openflowSubAgentInfo",
    ] {
        assert!(custom_records(&records, control).is_empty(), "{control}");
    }
    let ids: Vec<&str> = records
        .iter()
        .filter_map(|record| {
            record["item"]["role"]
                .as_str()
                .map(|_| record["id"].as_str().unwrap())
        })
        .collect();
    assert_eq!(ids, vec!["user-a", "asst-a", "user-b"]);

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    let branch_summary = listed
        .iter()
        .find(|summary| summary.file.as_str() == branch.file().as_str())
        .expect("user branch stays listed");
    assert!(branch_summary.parent_file.is_none());
}

#[tokio::test]
async fn fork_through_keeps_tool_pairs_and_before_returns_the_composer_draft() {
    let workspace = WorkspaceId::parse("/tmp/agent-fork-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let source = fork_history_bytes(&workspace);
    sessions.insert(&workspace, "source.jsonl", source.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let through = runtime
        .fork_session(&session, "asst-a", ForkPoint::Through)
        .await
        .unwrap();
    assert!(through.draft.is_none());
    assert_ne!(through.session.file().as_str(), "source.jsonl");
    assert_eq!(sessions.bytes(&workspace, "source.jsonl"), source);
    assert!(sessions.contains(&workspace, through.session.file().as_str()));

    let through_bytes = sessions.bytes(&workspace, through.session.file().as_str());
    let through_records = records(&through_bytes);
    assert!(through_records[0].get("parentSession").is_none());
    let ids = item_ids(&through_records);
    assert_eq!(ids, vec!["user-a", "asst-a", "result-a", "asst-b"]);
    let forks = custom_records(&through_records, "forked_from");
    assert_eq!(forks.len(), 1);
    assert_eq!(
        forks[0]["data"]["session"],
        json!(session.session_id().as_str())
    );
    assert_eq!(forks[0]["data"]["entryId"], json!("asst-a"));
    assert_eq!(forks[0]["data"]["point"], json!("through"));
    let contexts = custom_records(&through_records, "openflowProjectContext");
    assert_eq!(contexts.len(), 1);
    assert_eq!(contexts[0]["data"]["messageId"], json!("user-a"));
    assert_eq!(
        contexts[0]["data"]["sessionId"],
        json!(through.session.session_id().as_str())
    );

    let (through_snapshot, _) = runtime.subscribe(&through.session).await.unwrap();
    assert_eq!(through_snapshot.messages.len(), 2);
    let assistant = &through_snapshot.messages[1];
    assert_eq!(assistant.entry_id, "asst-a");
    assert!(assistant.parts.iter().any(|part| matches!(
        part,
        MessagePart::Tool { call, .. }
            if call.id == "call-1" && call.status == ToolStatus::Success
    )));
    assert!(assistant.content.contains("done"));

    let before = runtime
        .fork_session(&session, "user-b", ForkPoint::Before)
        .await
        .unwrap();
    let draft = before.draft.expect("draft for a user message");
    assert_eq!(draft.text, "second");
    assert_eq!(
        draft.attachments,
        vec![Attachment {
            name: "next.png".to_owned(),
            path: "assets/next.png".to_owned(),
            mime_type: "image/png".to_owned(),
        }]
    );
    assert_eq!(draft.mentions.len(), 1);
    assert_eq!(draft.mentions[0].label, "Next");
    assert_eq!(sessions.bytes(&workspace, "source.jsonl"), source);

    let before_bytes = sessions.bytes(&workspace, before.session.file().as_str());
    let before_records = records(&before_bytes);
    assert_eq!(
        item_ids(&before_records),
        vec!["user-a", "asst-a", "result-a", "asst-b"]
    );
    let (before_snapshot, _) = runtime.subscribe(&before.session).await.unwrap();
    assert_eq!(before_snapshot.messages.len(), 2);
    assert_eq!(before_snapshot.messages[0].content, "first");

    let again = runtime
        .fork_session(&before.session, "asst-b", ForkPoint::Through)
        .await
        .unwrap();
    assert!(again.draft.is_none());
    assert_eq!(
        sessions.bytes(&workspace, before.session.file().as_str()),
        before_bytes
    );
    let again_records = records(&sessions.bytes(&workspace, again.session.file().as_str()));
    let forks = custom_records(&again_records, "forked_from");
    assert_eq!(forks.len(), 2);
    assert_eq!(
        forks[1]["data"]["session"],
        json!(before.session.session_id().as_str())
    );

    let unknown = runtime
        .fork_session(&session, "missing", ForkPoint::Through)
        .await;
    assert_eq!(unknown.err(), Some(AgentError::ForkPointInvalid));
    let through_on_user = runtime
        .fork_session(&session, "user-b", ForkPoint::Through)
        .await;
    assert_eq!(through_on_user.err(), Some(AgentError::ForkPointInvalid));
    let before_on_assistant = runtime
        .fork_session(&session, "asst-b", ForkPoint::Before)
        .await;
    assert_eq!(
        before_on_assistant.err(),
        Some(AgentError::ForkPointInvalid)
    );
    assert_eq!(sessions.bytes(&workspace, "source.jsonl"), source);
}

#[tokio::test]
async fn fork_at_end_stops_before_a_trailing_user_message() {
    let workspace = WorkspaceId::parse("/tmp/agent-fork-at-end-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    sessions.insert(
        &workspace,
        "source.jsonl",
        session_bytes(&[
            header(
                "55555555-5555-4555-8555-555555555555",
                workspace.as_str(),
                None,
            ),
            item("user-a", "user", "first"),
            item("asst-a", "assistant", "done"),
            item("user-b", "user", "second"),
        ]),
        1,
    );
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let forked = runtime.fork_session_at_end(&session).await.unwrap();
    let forked_bytes = sessions.bytes(&workspace, forked.session.file().as_str());
    let forked_records = records(&forked_bytes);
    assert_eq!(item_ids(&forked_records), vec!["user-a", "asst-a"]);
    let forks = custom_records(&forked_records, "forked_from");
    assert_eq!(forks.len(), 1);
    assert_eq!(forks[0]["data"]["entryId"], json!("asst-a"));
    assert_eq!(forks[0]["data"]["point"], json!("through"));
}

#[tokio::test]
async fn fork_refuses_a_source_with_an_active_run() {
    let workspace = WorkspaceId::parse("/tmp/agent-fork-active-run-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let source = fork_history_bytes(&workspace);
    sessions.insert(&workspace, "source.jsonl", source.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let run = match runtime
        .send(
            &session,
            UserMessage::new("next"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(run) => run,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };

    let fork = runtime
        .fork_session(&session, "asst-a", ForkPoint::Through)
        .await;
    assert_eq!(fork.err(), Some(AgentError::RunActive));
    assert_eq!(sessions.bytes(&workspace, "source.jsonl"), source);
    drop(run);
}

#[tokio::test]
async fn fork_keeps_attachment_references_after_the_source_session_is_deleted() {
    let workspace = WorkspaceId::parse("/tmp/agent-fork-deletion-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    sessions.insert(
        &workspace,
        "source.jsonl",
        fork_history_bytes(&workspace),
        1,
    );
    let source_runtime = runtime(sessions.clone());
    let session = source_runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let forked = source_runtime
        .fork_session(&session, "asst-a", ForkPoint::Through)
        .await
        .unwrap();
    sessions.remove(&workspace, "source.jsonl");
    let forked_file = forked.session.file().clone();

    let reopened = runtime(sessions.clone());
    let fork = reopened
        .open_session(workspace.clone(), Some(forked_file))
        .await
        .unwrap();
    let (snapshot, _) = reopened.subscribe(&fork).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    let attachment = snapshot.messages[0]
        .attachments
        .first()
        .expect("attachment reference");
    assert_eq!(attachment.path(), "assets/note.txt");
    assert_eq!(snapshot.messages[0].content, "first");
}

#[tokio::test]
async fn fork_follows_the_active_branch_of_a_rewound_session() {
    let workspace = WorkspaceId::parse("/tmp/agent-fork-active-branch-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    sessions.insert(
        &workspace,
        "source.jsonl",
        session_bytes(&[
            header(
                "44444444-4444-4444-8444-444444444444",
                workspace.as_str(),
                None,
            ),
            item("user-a", "user", "first"),
            item_map(
                "asst-a",
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "one"}],
                    "stopReason": "stop",
                }),
            ),
            item("user-b", "user", "second"),
            item_map(
                "asst-b",
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "two"}],
                    "stopReason": "stop",
                }),
            ),
            custom("rewind", "openflowRewind", json!({"entryId": "asst-a"})),
        ]),
        1,
    );
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("source.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let through = runtime
        .fork_session(&session, "asst-a", ForkPoint::Through)
        .await
        .unwrap();
    let forked = records(&sessions.bytes(&workspace, through.session.file().as_str()));
    assert_eq!(item_ids(&forked), vec!["user-a", "asst-a"]);

    let rewound = runtime
        .fork_session(&session, "asst-b", ForkPoint::Through)
        .await;
    assert_eq!(rewound.err(), Some(AgentError::ForkPointInvalid));
}

fn fork_history_bytes(workspace: &WorkspaceId) -> Vec<u8> {
    session_bytes(&[
        header(
            "22222222-2222-4222-8222-222222222222",
            workspace.as_str(),
            None,
        ),
        item("user-a", "user", "first"),
        custom(
            "meta-a",
            "openflowUserMessage",
            json!({
                "messageId": "user-a",
                "content": "first",
                "attachments": [{
                    "name": "note.txt",
                    "path": "assets/note.txt",
                    "mimeType": "text/plain",
                }],
                "mentions": [],
            }),
        ),
        custom(
            "context-a",
            "openflowProjectContext",
            json!({
                "messageId": "user-a",
                "sessionId": "22222222-2222-4222-8222-222222222222",
                "epoch": "epoch-1",
            }),
        ),
        item_map(
            "asst-a",
            json!({
                "role": "assistant",
                "content": [
                    {"type": "toolCall", "id": "call-1", "name": "read", "arguments": {}},
                    {"type": "text", "text": "working"},
                ],
                "stopReason": "tool_calls",
            }),
        ),
        item_map(
            "result-a",
            json!({
                "role": "toolResult",
                "toolCallId": "call-1",
                "content": "file body",
                "isError": false,
            }),
        ),
        item_map(
            "asst-b",
            json!({
                "role": "assistant",
                "content": [{"type": "text", "text": "done"}],
                "stopReason": "stop",
            }),
        ),
        item("user-b", "user", "second"),
        custom(
            "meta-b",
            "openflowUserMessage",
            json!({
                "messageId": "user-b",
                "content": "second",
                "attachments": [{
                    "name": "next.png",
                    "path": "assets/next.png",
                    "mimeType": "image/png",
                }],
                "mentions": [{
                    "id": "33333333-3333-4333-8333-333333333333",
                    "label": "Next",
                    "source": {"kind": "asset", "path": "assets/next.png"},
                    "dataType": "STRING",
                    "value": "next",
                }],
            }),
        ),
        item_map(
            "asst-c",
            json!({
                "role": "assistant",
                "content": [{"type": "text", "text": "third"}],
                "stopReason": "stop",
            }),
        ),
    ])
}

fn item_ids(records: &[Value]) -> Vec<&str> {
    records
        .iter()
        .filter_map(|record| {
            record["item"]["role"]
                .as_str()
                .map(|_| record["id"].as_str().unwrap())
        })
        .collect()
}

#[tokio::test]
async fn delete_appends_a_record_and_preserves_earlier_lines() {
    let workspace = WorkspaceId::parse("/tmp/agent-delete-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let original = session_bytes(&[
        header("delete", workspace.as_str(), None),
        item("user-a", "user", "hello"),
        custom(
            "meta-a",
            "openflowUserMessage",
            json!({
                "messageId": "user-a",
                "content": "hello",
                "attachments": [],
                "mentions": [],
                "delivery": "steer",
            }),
        ),
        item_map(
            "asst-a",
            json!({
                "role": "assistant",
                "content": [{"type": "toolCall", "id": "call-1", "name": "echo", "arguments": {}}],
            }),
        ),
        item_map(
            "tool-a",
            json!({
                "role": "toolResult",
                "toolCallId": "call-1",
                "content": [{"type": "text", "text": "result"}],
            }),
        ),
    ]);
    sessions.insert(&workspace, "delete.jsonl", original.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("delete.jsonl").unwrap()),
        )
        .await
        .unwrap();

    runtime
        .apply(
            &session,
            AgentCommand::DeleteMessages {
                entry_ids: vec!["asst-a".to_owned()],
                reply_to: None,
            },
        )
        .await
        .unwrap();
    let after = sessions.bytes(&workspace, "delete.jsonl");
    assert!(after.starts_with(&original));
    assert_eq!(lines(&after).len(), lines(&original).len() + 1);
    let record: Value = serde_json::from_str(lines(&after).last().unwrap()).unwrap();
    assert_eq!(record["customType"], json!("openflowDeleted"));
    assert_eq!(record["data"]["entryIds"], json!(["asst-a", "tool-a"]));

    runtime
        .apply(
            &session,
            AgentCommand::DeleteMessages {
                entry_ids: vec!["user-a".to_owned()],
                reply_to: None,
            },
        )
        .await
        .unwrap();
    let after = sessions.bytes(&workspace, "delete.jsonl");
    let record: Value = serde_json::from_str(lines(&after).last().unwrap()).unwrap();
    assert_eq!(record["data"]["entryIds"], json!(["user-a", "meta-a"]));
    assert_eq!(record["data"]["delivery"], json!("steer"));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.messages.is_empty());
}

#[tokio::test]
async fn resend_appends_a_rewind_and_reopens_with_the_new_message() {
    let workspace = WorkspaceId::parse("/tmp/agent-resend-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let original = session_bytes(&[
        header("resend", workspace.as_str(), None),
        item("user-a", "user", "hello"),
        custom(
            "meta-a",
            "openflowUserMessage",
            json!({
                "messageId": "user-a",
                "content": "hello",
                "attachments": [],
                "mentions": [],
            }),
        ),
        item("asst-a", "assistant", "hi"),
    ]);
    sessions.insert(&workspace, "resend.jsonl", original.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("resend.jsonl").unwrap()),
        )
        .await
        .unwrap();

    let CommandOutcome::Prepared(run) = runtime
        .apply(
            &session,
            AgentCommand::Resend {
                message_id: "user-a".to_owned(),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));

    let bytes = sessions.bytes(&workspace, "resend.jsonl");
    let records = records(&bytes);
    let rewind = custom_records(&records, "openflowRewind");
    assert_eq!(rewind.len(), 1);
    assert_eq!(rewind[0]["data"]["entryId"], json!(""));
    assert!(records.iter().any(|record| record["id"] == json!("user-a")));

    runtime.close_session(&session).await.unwrap();
    let reopened = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("resend.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&reopened).await.unwrap();
    let users: Vec<&SessionMessage> = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::User)
        .collect();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].content, "hello");
    assert!(
        snapshot
            .messages
            .iter()
            .all(|message| message.role != SessionMessageRole::Assistant)
    );
}

#[tokio::test]
async fn copied_project_cwd_stays_header_data() {
    let workspace = WorkspaceId::parse("/tmp/agent-copied-project").unwrap();
    let original_project = WorkspaceId::parse("/tmp/agent-original-project").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    sessions.insert(
        &workspace,
        "copied.jsonl",
        session_bytes(&[
            header("copied", original_project.as_str(), None),
            item("a", "user", "hello"),
        ]),
        1,
    );
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("copied.jsonl").unwrap()),
        )
        .await
        .unwrap();
    runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: None,
            },
        )
        .await
        .unwrap();

    let records = records(&sessions.bytes(&workspace, "copied.jsonl"));
    assert_eq!(records[0]["cwd"], json!(original_project.as_str()));
    assert!(sessions.contains(&workspace, "copied.jsonl"));
    assert!(!sessions.contains(&original_project, "copied.jsonl"));
    assert!(sessions.bytes(&original_project, "copied.jsonl").is_empty());
}

#[tokio::test]
async fn foreign_sessions_are_refused_and_future_sessions_open_read_only_without_rewriting_bytes() {
    let workspace = WorkspaceId::parse("/tmp/agent-foreign-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let pi = include_bytes!("../fixtures/sessions/pi-tree-v3.jsonl").to_vec();
    let future = session_bytes(&[
        future_header("future", workspace.as_str()),
        item("a", "user", "future"),
    ]);
    sessions.insert(&workspace, "pi.jsonl", pi.clone(), 1);
    sessions.insert(&workspace, "future.jsonl", future.clone(), 1);
    let runtime = runtime(sessions.clone());

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed.iter().all(|summary| summary.readonly));

    let error = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("pi.jsonl").unwrap()),
        )
        .await;
    assert_eq!(error.err(), Some(AgentError::SessionInvalid));

    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("future.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.readonly);
    assert!(snapshot.messages.is_empty());
    let error = runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: None,
            },
        )
        .await;
    assert_eq!(error.err(), Some(AgentError::SessionInvalid));
    assert_eq!(sessions.bytes(&workspace, "pi.jsonl"), pi);
    assert_eq!(sessions.bytes(&workspace, "future.jsonl"), future);
    assert_eq!(counters_writes(&sessions), 0);
}

fn counters_writes(sessions: &FakeSessions) -> usize {
    sessions.counters.writes.load(Ordering::SeqCst)
}

#[tokio::test]
async fn compaction_keeps_ui_entries_and_round_trips() {
    let workspace = WorkspaceId::parse("/tmp/agent-compaction-session-test").unwrap();
    let sessions = Arc::new(FakeSessions::new(Arc::new(Counters::default())));
    let original = session_bytes(&[
        header("compaction", workspace.as_str(), None),
        item("user-a", "user", "hello"),
        item_map(
            "asst-a",
            json!({
                "role": "assistant",
                "content": [{"type": "text", "text": "hi"}],
            }),
        ),
        compaction(
            "compact-1",
            json!([{"role": "user", "content": "summary"}]),
            128,
        ),
        item("user-b", "user", "again"),
    ]);
    sessions.insert(&workspace, "compaction.jsonl", original.clone(), 1);
    let runtime = runtime(sessions.clone());
    let session = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("compaction.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 3);
    assert_eq!(snapshot.messages[0].content, "hello");
    assert_eq!(snapshot.messages[2].content, "again");
    let records = records(&sessions.bytes(&workspace, "compaction.jsonl"));
    assert_eq!(records.len(), 5);
    assert_eq!(records[3]["replacement"][0]["content"], json!("summary"));
    assert_eq!(records[3]["tokensBefore"], json!(128));
    assert_eq!(sessions.bytes(&workspace, "compaction.jsonl"), original);
}
