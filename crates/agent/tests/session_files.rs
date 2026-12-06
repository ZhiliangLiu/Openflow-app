use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent::*;

#[derive(Clone)]
struct FileState {
    bytes: Vec<u8>,
    revision: String,
    modified_ms: i64,
}

#[derive(Default)]
struct Counters {
    loads: AtomicUsize,
    replaces: AtomicUsize,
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

    fn insert(&mut self, workspace: &WorkspaceId, file: &str, bytes: Vec<u8>, revision: &str) {
        self.files.lock().unwrap().insert(
            (workspace.as_str().to_owned(), file.to_owned()),
            FileState {
                bytes,
                revision: revision.to_owned(),
                modified_ms: 1_700_000_000_000,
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

    fn set_revision(&self, workspace: &WorkspaceId, file: &str, revision: &str) {
        if let Some(state) = self
            .files
            .lock()
            .unwrap()
            .get_mut(&(workspace.as_str().to_owned(), file.to_owned()))
        {
            state.revision = revision.to_owned();
            state.modified_ms += 1;
        }
    }
}

impl SessionStore for FakeSessions {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            let mut listings = Vec::new();
            for ((root, name), state) in files.iter() {
                if root != workspace.as_str() {
                    continue;
                }
                let file = SessionFile::parse(name)?;
                listings.push(SessionListing::new(
                    file,
                    SessionRevision::from_host(state.revision.clone()),
                    state.modified_ms,
                    state.bytes.len() as u64,
                ));
            }
            Ok(listings)
        })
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
                revision: SessionRevision::from_host(state.revision),
            })
        })
    }

    fn create(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async { Err(AgentError::SessionWriteConflict) })
    }

    fn replace(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _expected: SessionRevision,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        self.counters.replaces.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(AgentError::SessionWriteConflict) })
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
        _request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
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

fn header(id: &str, version: u32, parent: Option<&str>) -> String {
    let parent = parent
        .map(|parent| format!(",\"parentSession\":\"{parent}\""))
        .unwrap_or_default();
    format!(
        "{{\"type\":\"session\",\"id\":\"{id}\",\"timestamp\":\"2026-01-01T00:00:00.000Z\",\"cwd\":\"/tmp/project\",\"version\":{version}{parent}}}\n"
    )
}

fn message(id: &str, parent: Option<&str>, role: &str, text: &str) -> String {
    let parent = parent
        .map(|parent| format!("\"{parent}\""))
        .unwrap_or_else(|| "null".to_owned());
    format!(
        "{{\"type\":\"message\",\"id\":\"{id}\",\"parentId\":{parent},\"timestamp\":\"2026-01-01T00:00:01.000Z\",\"message\":{{\"role\":\"{role}\",\"content\":\"{text}\"}}}}\n"
    )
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

#[tokio::test]
async fn damaged_session_files_are_listed_read_only_and_cached_by_revision() {
    let workspace = WorkspaceId::parse("/tmp/agent-session-files-test").unwrap();
    let counters = Arc::new(Counters::default());
    let mut sessions = FakeSessions::new(counters.clone());
    sessions.insert(
        &workspace,
        "good-one.jsonl",
        format!(
            "{}{}{}",
            header("good-one", 3, None),
            message("a", None, "user", "hello"),
            message("b", Some("a"), "assistant", "hi")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "good-two.jsonl",
        format!(
            "{}{}",
            header("good-two", 3, None),
            message("c", None, "user", "second")
        )
        .into_bytes(),
        "rev-1",
    );
    let truncated = format!(
        "{}{}{{\"type\":\"message\",\"id\":\"d\",\"parentId\":null,\"timest",
        header("truncated", 3, None),
        message("e", None, "user", "kept")
    )
    .into_bytes();
    sessions.insert(&workspace, "truncated.jsonl", truncated.clone(), "rev-1");
    sessions.insert(
        &workspace,
        "bad-json.jsonl",
        format!(
            "{}{}{{not json}}\n",
            header("bad-json", 3, None),
            message("f", None, "user", "before")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "duplicate-id.jsonl",
        format!(
            "{}{}{}",
            header("duplicate-id", 3, None),
            message("g", None, "user", "first"),
            message("g", Some("g"), "assistant", "again")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "future.jsonl",
        format!(
            "{}{}",
            header("future", 99, None),
            message("h", None, "user", "future")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "repeated-parent.jsonl",
        format!(
            "{}{}",
            header("repeated-parent", 3, None),
            message("self", Some("self"), "user", "cycle")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "unreadable.jsonl",
        format!(
            "{}{}",
            header("unreadable", 3, None),
            message("i", None, "user", "hidden")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "no-header.jsonl",
        message("k", None, "user", "headerless").into_bytes(),
        "rev-1",
    );
    sessions.mark_unreadable("unreadable.jsonl");
    sessions.insert(
        &workspace,
        "child.jsonl",
        format!(
            "{}{}",
            header("child", 3, Some("good-one.jsonl")),
            message("j", None, "user", "child")
        )
        .into_bytes(),
        "rev-1",
    );
    sessions.insert(
        &workspace,
        "child-path.jsonl",
        format!(
            "{}{}",
            header("child-path", 3, Some("/tmp/other/child.jsonl")),
            message("k", None, "user", "child path")
        )
        .into_bytes(),
        "rev-1",
    );
    let sessions = Arc::new(sessions);
    let runtime = runtime(sessions.clone());

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(listed.len(), 9);
    let first_loads = counters.loads.load(Ordering::SeqCst);
    assert_eq!(first_loads, 11);

    let by_file = |name: &str| {
        listed
            .iter()
            .find(|summary| summary.file.as_str() == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert!(!by_file("good-one.jsonl").readonly);
    assert_eq!(by_file("good-one.jsonl").message_count, 2);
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
    assert_eq!(future.name.as_deref(), Some("future"));
    assert!(by_file("repeated-parent.jsonl").readonly);
    let unreadable = by_file("unreadable.jsonl");
    assert!(unreadable.readonly);
    assert_eq!(
        unreadable.session_id,
        types::SessionId::parse("unreadable").unwrap()
    );
    let no_header = by_file("no-header.jsonl");
    assert!(no_header.readonly);
    assert!(no_header.name.is_none());
    assert_eq!(
        no_header.session_id,
        types::SessionId::parse("no-header").unwrap()
    );
    assert!(
        listed
            .iter()
            .all(|summary| summary.file.as_str() != "child.jsonl")
    );
    assert!(
        listed
            .iter()
            .all(|summary| summary.file.as_str() != "child-path.jsonl")
    );

    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(counters.loads.load(Ordering::SeqCst), first_loads);
    assert_eq!(listed.len(), 9);

    sessions.set_revision(&workspace, "good-one.jsonl", "rev-2");
    let listed = runtime.list_sessions(&workspace).await.unwrap();
    assert_eq!(counters.loads.load(Ordering::SeqCst), first_loads + 1);
    assert_eq!(listed.len(), 9);

    assert_eq!(counters.replaces.load(Ordering::SeqCst), 0);
    assert_eq!(sessions.bytes(&workspace, "truncated.jsonl"), truncated);
}
