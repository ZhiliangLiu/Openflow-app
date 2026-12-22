use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::Value;

use crate::contracts::{
    AgentDependencies, AgentError, AttachmentStore, AutomationLease, AutomationRevision,
    AutomationSnapshot, AutomationStore, Clock, ExecutionEnvironment, FrozenProjectContext,
    HostEnvironment, ImageInput, ImageReference, InternalRun, MentionMedia, ModelEvents,
    ModelResolveRequest, ModelResolver, ModelSelection, ModelStream, PatchFileView,
    PluginContributionRecord, PluginPromptDropRecord, PluginPromptSnapshotRecord, PromptResources,
    QuestionAnswer, QuestionRequest, QuestionSink, RemoteTeamPort, RemoteTeamReply,
    RemoteTeamRequest, RunAdmission, RunCompletion, RunOptions, RunSource, SessionFile,
    SessionListing, SessionMessage, SessionRevision, SessionSnapshot, SessionStore, SkillCatalog,
    StoredSession, TeamCatalog, TeamDefinition, TeamSummary, Tool, ToolProvider, ToolRequest,
    UserMessage, WorkspaceFiles, WorkspaceId,
};
use crate::execution::SandboxedFiles;
use crate::runtime::{RunAdmissionMode, RunKind, RuntimeInner, SessionOpenRequest};
use crate::sandbox::{CommandRequest, SandboxPolicy};
use crate::session::SubAgentRecord;

pub fn session_snapshot(messages: Vec<SessionMessage>) -> SessionSnapshot {
    SessionSnapshot {
        sequence: 0,
        file: SessionFile::new(),
        session_id: types::SessionId::new(),
        name: None,
        messages,
        plan: crate::contracts::PlanState::default(),
        goal: None,
        sub_agents: Vec::new(),
        provider_id: None,
        model_id: None,
        thinking_level: None,
        session_context_limit: crate::contracts::ContextLimit::default(),
        parent_file: None,
        running: false,
        scheduled: false,
        run_id: None,
        queue: crate::contracts::AgentQueue::default(),
        stats: crate::contracts::AgentStats::default(),
        context_usage: None,
        checklist: None,
        readonly: false,
        terminal: None,
        prompt_decisions: Vec::new(),
        plugin_session: crate::contracts::PluginSessionView::default(),
    }
}

pub fn is_session_title_request(request: &providers::TextRequest) -> bool {
    request.system.as_deref() == Some(crate::runtime::SESSION_TITLE_SYSTEM_PROMPT)
        && request.max_output_tokens == Some(crate::runtime::SESSION_TITLE_MAX_OUTPUT_TOKENS)
}

pub fn is_session_title_request_body(body: &str) -> bool {
    body.contains("Generate a concise title for this conversation in the user's language.")
}

pub fn session_title_stream(request: &providers::TextRequest) -> Option<ModelEvents> {
    is_session_title_request(request).then(|| {
        let events = vec![Ok(providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        })];
        Box::pin(stream::iter(events)) as ModelEvents
    })
}

pub async fn apply_patch(
    files: Arc<dyn WorkspaceFiles>,
    environment: ExecutionEnvironment,
    input: &str,
) -> Result<Vec<PatchFileView>, AgentError> {
    let patch = crate::patch::parse(input)?;
    let views = patch.views();
    let sandboxed = SandboxedFiles::new(files, environment);
    patch.apply(&sandboxed).await?;
    Ok(views)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

pub fn compaction_replacement() -> Result<Vec<Value>, AgentError> {
    let mut document = crate::session::new_session_document(
        "compaction-session".to_owned(),
        "/tmp/workspace".to_owned(),
        "2026-01-01T00:00:00.000Z".to_owned(),
    );
    document.append_message(
        "user",
        Value::String("first".to_owned()),
        "2026-01-01T00:00:01.000Z",
    )?;
    let kept = document.append_message(
        "assistant",
        Value::String("second".to_owned()),
        "2026-01-01T00:00:02.000Z",
    )?;
    document.append_compaction("summary", &kept, 10, None, None, "2026-01-01T00:00:03.000Z")?;
    Ok(document
        .compaction_replacement()
        .map(|values| values.to_vec())
        .unwrap_or_default())
}

pub fn reasoning_replay(
    part: &Value,
    selection: &ModelSelection,
) -> Option<providers::ReasoningReplay> {
    crate::model_client::reasoning_replay(part, selection)
}

pub async fn run_command(
    environment: ExecutionEnvironment,
    argv: Vec<String>,
    cancel: types::CancellationToken,
) -> Result<CommandOutput, AgentError> {
    let result = crate::sandbox::run(
        CommandRequest {
            argv,
            working_directory: environment.root.clone(),
            environment: Vec::new(),
            timeout: Some(Duration::from_secs(10)),
            unsandboxed: false,
            policy: SandboxPolicy::WorkspaceWrite,
        },
        &environment,
        &cancel,
    )
    .await?;
    Ok(CommandOutput {
        exit_code: result.exit_code,
        stdout: result.stdout,
        stderr: result.stderr,
        timed_out: result.timed_out,
    })
}

struct PromptNoModel;

impl ModelStream for PromptNoModel {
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

struct PromptNoResolver;

impl ModelResolver for PromptNoResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async { Err(AgentError::ModelUnavailable) })
    }
}

type PromptSessionFiles = Mutex<HashMap<(String, String), (Vec<u8>, String)>>;

struct PromptMemorySessions {
    files: PromptSessionFiles,
    revision: AtomicU64,
}

impl PromptMemorySessions {
    fn new() -> Self {
        Self {
            files: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(1),
        }
    }
}

impl SessionStore for PromptMemorySessions {
    fn list(
        &self,
        _workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        let entry = self
            .files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
            .cloned();
        Box::pin(async move {
            let (bytes, revision) = entry.ok_or(AgentError::SessionNotFound)?;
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
        let revision = format!("rev-{}", self.revision.fetch_add(1, Ordering::SeqCst));
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key, (bytes, revision.clone()));
        Box::pin(async move { Ok(SessionRevision::from_host(revision)) })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        _expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        let revision = format!("rev-{}", self.revision.fetch_add(1, Ordering::SeqCst));
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key, (bytes, revision.clone()));
        Box::pin(async move { Ok(SessionRevision::from_host(revision)) })
    }
}

struct PromptNoAttachments;

impl AttachmentStore for PromptNoAttachments {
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

struct PromptNoQuestions;

impl QuestionSink for PromptNoQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async { Err(AgentError::QuestionInvalid) })
    }
}

struct PromptFixedSkills(PromptResources);

impl SkillCatalog for PromptFixedSkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        let resources = self.0.clone();
        Box::pin(async move { Ok(resources) })
    }
}

struct PromptNoTeams;

impl TeamCatalog for PromptNoTeams {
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

struct PromptNoRemoteTeams;

impl RemoteTeamPort for PromptNoRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
    }
}

struct PromptNoAdmission;

impl RunAdmission for PromptNoAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct PromptNoAutomations;

struct PromptNoLease;

impl AutomationStore for PromptNoAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Ok(Box::new(PromptNoLease) as Box<dyn AutomationLease>) })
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

impl AutomationLease for PromptNoLease {
    fn replace<'lease>(
        &'lease self,
        _expected: &'lease AutomationRevision,
        _bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async { Ok(AutomationRevision::from_host("1")) })
    }
}

struct PromptFixedClock(i64);

impl Clock for PromptFixedClock {
    fn wall_time_ms(&self) -> i64 {
        self.0
    }

    fn sleep(
        &self,
        _duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct PromptNoTools;

impl ToolProvider for PromptNoTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptSessionRecords {
    pub snapshots: Vec<PluginPromptSnapshotRecord>,
    pub contributions: Vec<PluginContributionRecord>,
    pub contributions_history: Vec<Vec<PluginContributionRecord>>,
    pub drops: Vec<PluginPromptDropRecord>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "system prompt test helper mirrors build_system_prompt inputs"
)]
pub async fn build_system_prompt(
    resources: &PromptResources,
    environment: HostEnvironment,
    now_ms: i64,
    plan_active: bool,
    tools: &[Arc<dyn Tool>],
    scheduled: bool,
    subagent: bool,
    cheat_sheet: Option<&str>,
) -> Result<String, AgentError> {
    let (request, _) = build_prompt_request_with_extensions(
        resources,
        environment,
        now_ms,
        plan_active,
        tools,
        scheduled,
        subagent,
        cheat_sheet,
        1,
        Arc::new(crate::extensions::NoExtensions),
    )
    .await?;
    Ok(request.system.unwrap_or_default())
}

#[expect(
    clippy::too_many_arguments,
    reason = "system prompt test helper mirrors build_system_prompt inputs"
)]
pub async fn build_prompt_request_with_extensions(
    resources: &PromptResources,
    environment: HostEnvironment,
    now_ms: i64,
    plan_active: bool,
    tools: &[Arc<dyn Tool>],
    scheduled: bool,
    subagent: bool,
    cheat_sheet: Option<&str>,
    repetitions: usize,
    extensions: Arc<dyn crate::extensions::AgentExtensions>,
) -> Result<(providers::TextRequest, PromptSessionRecords), AgentError> {
    build_prompt_request_with_teams(
        resources,
        environment,
        now_ms,
        plan_active,
        tools,
        scheduled,
        subagent,
        cheat_sheet,
        repetitions,
        extensions,
        Arc::new(PromptNoTeams),
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "system prompt test helper mirrors build_system_prompt inputs"
)]
pub async fn build_prompt_request_with_teams(
    resources: &PromptResources,
    environment: HostEnvironment,
    now_ms: i64,
    plan_active: bool,
    tools: &[Arc<dyn Tool>],
    scheduled: bool,
    subagent: bool,
    cheat_sheet: Option<&str>,
    repetitions: usize,
    extensions: Arc<dyn crate::extensions::AgentExtensions>,
    teams: Arc<dyn TeamCatalog>,
) -> Result<(providers::TextRequest, PromptSessionRecords), AgentError> {
    let dependencies = AgentDependencies::new(
        Arc::new(PromptNoModel),
        Arc::new(PromptNoResolver),
        Arc::new(PromptMemorySessions::new()),
        Arc::new(PromptNoAttachments),
        Arc::new(PromptNoQuestions),
        Arc::new(PromptFixedSkills(resources.clone())),
        teams,
        Arc::new(PromptNoRemoteTeams),
        Arc::new(PromptNoAdmission),
        Arc::new(PromptNoAutomations),
        Arc::new(PromptFixedClock(now_ms)),
        Arc::new(PromptNoTools),
    )
    .with_environment(environment)
    .with_extensions(extensions);
    let inner = Arc::new(RuntimeInner {
        dependencies,
        sessions: Mutex::new(HashMap::new()),
        runs: Mutex::new(HashMap::new()),
        automation: Mutex::new(crate::automation::AutomationManager::default()),
        command_sessions: crate::codex_tools::command_sessions(),
        sandboxed_auto_approve: Default::default(),
        finalizing_subagents: Mutex::new(HashSet::new()),
    });
    let workspace = WorkspaceId::parse("/tmp/agent-prompt-test")?;
    let handle = inner
        .clone()
        .open_session(workspace.clone(), SessionOpenRequest::New)
        .await?;
    let state = inner
        .session_state(&handle)
        .ok_or(AgentError::RunNotFound)?;
    let timestamp = "2026-01-01T00:00:00.000Z";
    {
        let mut loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if plan_active {
            crate::modes::save_plan(&mut loaded.document, true, timestamp)?;
        }
        if subagent {
            let record = SubAgentRecord {
                file: handle.file().as_str().to_owned(),
                run_id: None,
                parent_file: "parent.jsonl".to_owned(),
                name: "subagent".to_owned(),
                task: "delegated task".to_owned(),
                status: "running".to_owned(),
                result: None,
                provider_id: None,
                model_id: None,
                thinking_level: None,
            };
            loaded.document.append_subagent_info(&record, timestamp)?;
        }
        if let Some(sheet) = cheat_sheet {
            let frozen = FrozenProjectContext::new(sheet.to_owned(), Value::Null, Vec::new());
            crate::context::append_project_context(
                &mut loaded.document,
                "prompt-task",
                handle.session_id().as_str(),
                &frozen,
                timestamp,
            )?;
        }
    }
    let selection = ModelSelection::new(
        "fixture",
        providers::Protocol::OpenAiResponses,
        "fixture-model",
        100_000,
        4_096,
    );
    let prepared = if scheduled {
        Some(inner.prepare(
            state.clone(),
            InternalRun {
                run_id: types::RunId::new(),
                workspace,
                session: handle,
                source: RunSource::Automation {
                    task_id: "prompt-task".to_owned(),
                    run_id: "prompt-run".to_owned(),
                },
            },
            UserMessage::new(String::new()),
            RunOptions::new(selection.clone()),
            RunKind::Chat,
            None,
            RunAdmissionMode::Internal,
        )?)
    } else {
        None
    };
    let mut request: Option<providers::TextRequest> = None;
    for _ in 0..repetitions.max(1) {
        request = Some(
            inner
                .build_request(
                    &state,
                    &selection,
                    tools,
                    "prompt-task",
                    &types::CancellationToken::new(),
                )
                .await?,
        );
    }
    drop(prepared);
    let records = {
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        PromptSessionRecords {
            snapshots: loaded.document.plugin_prompt_snapshots(),
            contributions: loaded
                .document
                .last_plugin_contributions()
                .unwrap_or_default(),
            contributions_history: loaded.document.plugin_contributions_history(),
            drops: loaded.document.plugin_prompt_drops(),
        }
    };
    Ok((request.ok_or(AgentError::RunFailed)?, records))
}
