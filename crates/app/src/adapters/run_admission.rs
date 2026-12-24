use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use agent::{
    AgentCommand, AgentDependencies, AgentError, AgentEvent, AgentQueue, AgentRuntime, Attachment,
    AttachmentStore, CommandOutcome, ContextLimit, EventStream, ForkPoint, ForkedSession,
    HostEnvironment, ImageInput, ImageReference, InternalRun, MentionMedia, QueueCommand,
    QueueOutcome, RunAdmission, RunCompletion,
    RunHandle, RunOutcome, RunSource, SendOutcome, SessionDelivery, SessionFile, SessionHandle,
    SessionListing, SessionRevision, SessionSnapshot, SessionStore, StoredSession, TeamCatalog,
    TeamDefinition, TeamSummary, Tool, ToolProvider, ToolRequest, ToolScope, ToolStatus,
    UserMessage, WorkspaceId,
};
use tokio::sync::oneshot;
use types::{CancellationToken, RunId, TaskId};
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot};

use crate::adapters::attachment_store::WorkspaceAttachmentStore;
use crate::adapters::automation_store::WorkspaceAutomationStore;
use crate::adapters::canvas_tools::AppCanvasAndWorkspaceToolProvider;
use crate::adapters::clock::SystemClock;
use crate::adapters::execution_host::{
    ExecutionTemporaries, build_execution_host, refresh_project_after_command,
};
use crate::adapters::memory_store::AppMemoryStore;
use crate::adapters::model_stream::{AppModelResolver, AppModelStream};
use crate::adapters::question_sink::AppQuestionSink;
use crate::adapters::session_store::{AgentLifecycle, WorkspaceSessionStore};
use crate::adapters::skill_catalog::{AppSkillCatalog, agent_system_prompt};
use crate::adapters::plugin_tool_provider::PluginToolProvider;
use crate::adapters::team_catalog::WorkspaceTeamCatalog;
use crate::adapters::tool_provider::AppToolProvider;
use crate::project_library::LegacyMigrationSource;
use crate::prompt_help::{PromptHelpRunContext, build_frozen_context, prompt_help_run_context};
use crate::tasks::TaskDescriptor;
use crate::{
    AgentCommandResult, AgentMessage, AgentOutput, AppError, AppHandle, PortFuture, ProjectSummary,
    PromptHelpIntent, PromptHelpTurn, Shared, StateMutex, SymbolCategory, SymbolId, TaskHandle,
    TaskSource, TaskState, TaskType, app_error,
};

const MAX_INLINE_TEXT_BYTES: usize = 400_000;
const MAX_INLINE_TEXT_CHARS: usize = 100_000;

enum AgentSessionTarget {
    Current,
    Existing(SessionFile),
    New,
}

#[derive(Clone)]
pub(crate) struct ActiveRunBinding {
    pub(crate) run_id: RunId,
    pub(crate) project_id: u64,
    pub(crate) project_summary: ProjectSummary,
    pub(crate) task_id: TaskId,
    pub(crate) execution_id: u64,
    pub(crate) session: SessionHandle,
    pub(crate) scope: ToolScope,
    pub(crate) migration_source: Option<Arc<LegacyMigrationSource>>,
    pub(crate) prompt_help: Option<PromptHelpRunContext>,
}

#[derive(Default)]
struct RunRegistryState {
    runs: HashMap<RunId, ActiveRunBinding>,
    execution_scopes: HashMap<RunId, ToolScope>,
}

#[derive(Default)]
pub(crate) struct RunRegistry {
    inner: StateMutex<RunRegistryState>,
    migration_sources: StateMutex<HashMap<SessionFile, Arc<LegacyMigrationSource>>>,
}

impl RunRegistry {
    pub(crate) fn set_migration_source(
        &self,
        session: SessionFile,
        source: Arc<LegacyMigrationSource>,
    ) {
        self.migration_sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(session, source);
    }

    pub(crate) fn migration_source_for(
        &self,
        session: &SessionFile,
    ) -> Option<Arc<LegacyMigrationSource>> {
        self.migration_sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(session)
            .cloned()
    }

    pub(crate) fn clear_migration_sources(&self) {
        self.migration_sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
    pub(crate) fn insert(&self, mut binding: ActiveRunBinding) {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(scope) = state.execution_scopes.get(&binding.run_id).copied()
            && scope == ToolScope::Scheduled
        {
            binding.scope = ToolScope::Scheduled;
        }
        state.runs.insert(binding.run_id.clone(), binding);
    }

    pub(crate) fn remove(&self, run_id: &RunId) -> Option<ActiveRunBinding> {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state.execution_scopes.remove(run_id);
        state.runs.remove(run_id)
    }

    pub(crate) fn get(&self, run_id: &RunId) -> Option<ActiveRunBinding> {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state.runs.get(run_id).cloned()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn record_execution(&self, run_id: RunId, scope: ToolScope) {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state.execution_scopes.insert(run_id.clone(), scope);
        if let Some(binding) = state.runs.get_mut(&run_id)
            && scope == ToolScope::Scheduled
        {
            binding.scope = ToolScope::Scheduled;
        }
    }

    pub(crate) fn active_bindings(&self) -> Vec<ActiveRunBinding> {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state.runs.values().cloned().collect()
    }

    pub(crate) fn for_approval(
        &self,
        current_project_id: Option<u64>,
        run_id: Option<&RunId>,
    ) -> Option<ActiveRunBinding> {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(run_id) = run_id {
            return state.runs.get(run_id).cloned();
        }
        let project_id = current_project_id?;
        let mut matches = state
            .runs
            .values()
            .filter(|binding| binding.project_id == project_id);
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.clone())
    }

    pub(crate) fn runs_for_project(&self, project_id: u64) -> Vec<RunId> {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state
            .runs
            .values()
            .filter(|binding| binding.project_id == project_id)
            .map(|binding| binding.run_id.clone())
            .collect()
    }

    pub(crate) fn all_run_ids(&self) -> Vec<RunId> {
        let state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        state.runs.keys().cloned().collect()
    }
}

struct ProjectWorkspaceContext {
    workspace_id: WorkspaceId,
    root: WorkspaceRoot,
    session_store: Arc<WorkspaceSessionStore>,
    sessions: Vec<SessionHandle>,
}

struct DynamicWorkspaceStores {
    projects: Arc<StateMutex<HashMap<u64, ProjectWorkspaceContext>>>,
    handle: Weak<Shared>,
}

impl DynamicWorkspaceStores {
    fn plugin_teams(&self) -> Vec<crate::adapters::team_catalog::PluginTeamRoot> {
        self.handle
            .upgrade()
            .map(AppHandle)
            .map(|handle| crate::plugin_assistant::assistant_team_roots(&handle))
            .unwrap_or_default()
    }

    fn resolve(&self, workspace: &WorkspaceId) -> Option<(WorkspaceRoot, WorkspaceId)> {
        let projects = self
            .projects
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        projects.values().find_map(|context| {
            if &context.workspace_id == workspace {
                Some((context.root.clone(), context.workspace_id.clone()))
            } else {
                None
            }
        })
    }

    fn session_store(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Arc<WorkspaceSessionStore>, AgentError> {
        self.projects
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .find(|context| &context.workspace_id == workspace)
            .map(|context| Arc::clone(&context.session_store))
            .ok_or(AgentError::SessionNotFound)
    }
}

impl SessionStore for DynamicWorkspaceStores {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> PortFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            self.session_store(&workspace)?
                .list(workspace)
                .await
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> PortFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async move {
            self.session_store(&workspace)?
                .load(workspace, file)
                .await
        })
    }

    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            self.session_store(&workspace)?
                .create(workspace, file, bytes)
                .await
        })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            self.session_store(&workspace)?
                .replace(workspace, file, expected, bytes)
                .await
        })
    }

    fn append(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        appended: Vec<u8>,
    ) -> PortFuture<'_, Result<Option<SessionRevision>, AgentError>> {
        Box::pin(async move {
            self.session_store(&workspace)?
                .append(workspace, file, expected, appended)
                .await
        })
    }
}

impl AttachmentStore for DynamicWorkspaceStores {
    fn snapshot_media(
        &self,
        workspace: WorkspaceId,
        source: MentionMedia,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Err(AgentError::MentionInvalid);
            };
            WorkspaceAttachmentStore::new(root, workspace_id)
                .snapshot_media(workspace, source, cancel)
                .await
        })
    }

    fn read(
        &self,
        workspace: WorkspaceId,
        reference: ImageReference,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Err(AgentError::AttachmentInvalid);
            };
            WorkspaceAttachmentStore::new(root, workspace_id)
                .read(workspace, reference, cancel)
                .await
        })
    }

    fn publish(
        &self,
        workspace: WorkspaceId,
        image: ImageInput,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Err(AgentError::AttachmentInvalid);
            };
            WorkspaceAttachmentStore::new(root, workspace_id)
                .publish(workspace, image, cancel)
                .await
        })
    }
}

impl TeamCatalog for DynamicWorkspaceStores {
    fn list(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Ok(Vec::new());
            };
            WorkspaceTeamCatalog::new(root, workspace_id)
                .with_plugin_teams(self.plugin_teams())
                .list(workspace, cancel)
                .await
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Err(AgentError::InvalidCommand("workspace".to_owned()));
            };
            WorkspaceTeamCatalog::new(root, workspace_id)
                .with_plugin_teams(self.plugin_teams())
                .load(workspace, team_id, cancel)
                .await
        })
    }

    fn write_resource(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        path: String,
        content: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let Some((root, workspace_id)) = self.resolve(&workspace) else {
                return Err(AgentError::InvalidCommand("workspace".to_owned()));
            };
            WorkspaceTeamCatalog::new(root, workspace_id)
                .with_plugin_teams(self.plugin_teams())
                .write_resource(workspace, team_id, path, content, cancel)
                .await
        })
    }
}

struct GracefulConnectorToolProvider {
    handle: Weak<Shared>,
}

impl ToolProvider for GracefulConnectorToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if request.scope == ToolScope::PromptHelp {
                return Ok(Vec::new());
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(Vec::new());
            };
            match handle.connector_tools(request, cancel).await {
                Ok(tools) => Ok(tools),
                Err(error) => {
                    logging::debug!(
                        error.code = %error.code(),
                        "app.connector_tools_skipped_for_agent_run"
                    );
                    Ok(Vec::new())
                }
            }
        })
    }
}

struct AppRunAdmission {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
    temporaries: Arc<ExecutionTemporaries>,
}

impl RunAdmission for AppRunAdmission {
    fn bind(
        &self,
        run: InternalRun,
        completion: RunCompletion,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if self.runs.get(&run.run_id).is_some() {
                return Ok(());
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::Cancelled);
            };
            let run_session = run.session.file().clone();
            let (project_id, project_summary, scope, migration_source) = {
                let state = handle.state();
                if state.available().is_err() {
                    return Err(AgentError::Cancelled);
                }
                match &run.source {
                    RunSource::SubAgent { parent_run_id } => {
                        let parent = self
                            .runs
                            .get(parent_run_id)
                            .ok_or(AgentError::RunNotFound)?;
                        let current = state.project.as_ref().map(|project| project.id);
                        if current != Some(parent.project_id) {
                            return Err(AgentError::RunNotFound);
                        }
                        let child_scope = resolve_child_scope(parent.scope);
                        (
                            parent.project_id,
                            parent.project_summary,
                            child_scope,
                            parent.migration_source,
                        )
                    }
                    RunSource::Automation { .. } => {
                        let project = state
                            .project
                            .as_ref()
                            .ok_or(AgentError::AutomationUnavailable)?;
                        let expected = format!("project-{}", project.id);
                        if run.workspace.as_str() != expected {
                            return Err(AgentError::AutomationUnavailable);
                        }
                        (
                            project.id,
                            project.summary.clone(),
                            ToolScope::Scheduled,
                            None,
                        )
                    }
                    RunSource::User => {
                        let project = state.project.as_ref().ok_or(AgentError::SessionNotFound)?;
                        let expected = format!("project-{}", project.id);
                        if run.workspace.as_str() != expected {
                            return Err(AgentError::SessionNotFound);
                        }
                        let scope = if run_session.prompt_help_node().is_some() {
                            ToolScope::PromptHelp
                        } else {
                            ToolScope::Main
                        };
                        (
                            project.id,
                            project.summary.clone(),
                            scope,
                            self.runs.migration_source_for(&run_session),
                        )
                    }
                }
            };
            let scope = resolve_bound_scope(
                scope,
                run.scheduled,
                run_session.prompt_help_node().is_some(),
            );
            let prompt_help = prompt_help_run_context(&handle, &run.session, None);
            let cancel_callback = {
                let token = cancel.clone();
                Arc::new(move || token.cancel()) as Arc<dyn Fn() + Send + Sync>
            };
            let descriptor = TaskDescriptor::new(TaskType::AgentRun).with_source(
                TaskSource::project(project_id, project_summary.name().to_owned()),
            );
            let registration = handle.register_task_with(
                TaskId::new(),
                Some(project_id),
                TaskState::Running,
                descriptor,
                Some(cancel_callback),
            );
            let run_id = run.run_id.clone();
            let session = run.session.clone();
            self.runs.insert(ActiveRunBinding {
                run_id: run_id.clone(),
                project_id,
                project_summary,
                task_id: registration.task_id.clone(),
                execution_id: registration.execution_id,
                session: run.session,
                scope,
                migration_source,
                prompt_help,
            });
            let watcher = if cfg!(target_os = "macos")
                && let Ok(manager) = AgentManager::for_handle(&handle)
            {
                manager
                    .runtime
                    .subscribe(&session)
                    .await
                    .ok()
                    .map(|(_, stream)| {
                        let handle = handle.clone();
                        handle.0.runtime.spawn(watch_command_tool_completions(
                            handle.clone(),
                            project_id,
                            run_id.clone(),
                            stream,
                        ))
                    })
            } else {
                None
            };
            let runs = Arc::clone(&self.runs);
            let temporaries = Arc::clone(&self.temporaries);
            let task_id = registration.task_id;
            let execution_id = registration.execution_id;
            let runtime_handle = handle.0.runtime.clone();
            runtime_handle.spawn(async move {
                let outcome =
                    normalize_cancelled_outcome(&handle, &task_id, project_id, completion.await);
                if let Some(task) = watcher {
                    let abort_handle = task.abort_handle();
                    if tokio::time::timeout(std::time::Duration::from_secs(2), task)
                        .await
                        .is_err()
                    {
                        abort_handle.abort();
                    }
                }
                runs.remove(&run_id);
                temporaries.remove_run(&run_id);
                handle.finish_task_execution(
                    &task_id,
                    execution_id,
                    task_state_for_run(&handle, &task_id, &outcome),
                );
            });
            Ok(())
        })
    }
}

pub(crate) struct AgentManager {
    handle: Weak<Shared>,
    runtime: AgentRuntime,
    projects: Arc<StateMutex<HashMap<u64, ProjectWorkspaceContext>>>,
    runs: Arc<RunRegistry>,
    temporaries: Arc<ExecutionTemporaries>,
    automations_started: tokio::sync::OnceCell<()>,
}

impl AgentManager {
    pub(crate) fn for_handle(handle: &AppHandle) -> Result<Arc<Self>, AppError> {
        let weak = Arc::downgrade(&handle.0);
        handle.0.agent.get_or_init(|| {
            let projects = Arc::new(StateMutex::new(HashMap::new()));
            let runs = Arc::new(RunRegistry::default());
            let temporaries = Arc::new(ExecutionTemporaries::new());
            let dynamic = Arc::new(DynamicWorkspaceStores {
                projects: Arc::clone(&projects),
                handle: Weak::clone(&weak),
            });
            let tool_provider = Arc::new(AppToolProvider::new(vec![
                Arc::new(AppCanvasAndWorkspaceToolProvider::new(
                    Weak::clone(&weak),
                    Arc::clone(&runs),
                )),
                Arc::new(GracefulConnectorToolProvider {
                    handle: Weak::clone(&weak),
                }),
                Arc::new(PluginToolProvider::new(Weak::clone(&weak))),
            ]));
            let mut dependencies = AgentDependencies::new(
                Arc::new(AppModelStream::new(Weak::clone(&weak))),
                Arc::new(AppModelResolver::new(Weak::clone(&weak))),
                Arc::clone(&dynamic) as Arc<dyn SessionStore>,
                Arc::clone(&dynamic) as Arc<dyn AttachmentStore>,
                Arc::new(AppQuestionSink::new(Weak::clone(&weak), Arc::clone(&runs))),
                Arc::new(AppSkillCatalog::new(Weak::clone(&weak))),
                Arc::clone(&dynamic) as Arc<dyn TeamCatalog>,
                Arc::new(AppRunAdmission {
                    handle: Weak::clone(&weak),
                    runs: Arc::clone(&runs),
                    temporaries: Arc::clone(&temporaries),
                }),
                Arc::new(WorkspaceAutomationStore::new(handle)),
                Arc::new(SystemClock::new()),
                tool_provider,
            )
            .with_environment(HostEnvironment {
                platform: std::env::consts::OS.to_owned(),
                time_zone: "UTC".to_owned(),
                system_prompt: agent_system_prompt(handle),
            })
            .with_max_system_prompt_chars(handle.max_system_prompt_chars())
            .with_audit_root(handle.0.data_directory.clone());
            if let Some(host) = build_execution_host(
                Weak::clone(&weak),
                Arc::clone(&runs),
                Arc::clone(&temporaries),
            ) {
                dependencies = dependencies.with_execution_host(host);
            }
            dependencies = dependencies.with_project_context(handle.agent_project_context());
            dependencies =
                dependencies.with_memory_store(Arc::new(AppMemoryStore::new(Weak::clone(&weak))));
            dependencies = dependencies.with_extensions(Arc::new(
                crate::adapters::plugin_agent_extensions::PluginAgentExtensions::new(Weak::clone(
                    &weak,
                )),
            ));
            let runtime = AgentRuntime::new(dependencies).map_err(AppError::from)?;
            Ok(Arc::new(Self {
                handle: weak,
                runtime,
                projects,
                runs,
                temporaries,
                automations_started: tokio::sync::OnceCell::new(),
            }))
        })
    }

    pub(crate) fn set_migration_source(
        &self,
        session: SessionFile,
        source: Arc<LegacyMigrationSource>,
    ) {
        self.runs.set_migration_source(session, source);
    }

    fn app_handle(&self) -> Result<AppHandle, AppError> {
        self.handle
            .upgrade()
            .map(AppHandle)
            .ok_or_else(|| app_error("app.shutdown_in_progress"))
    }

    pub(crate) fn ensure_current_project(
        &self,
    ) -> Result<(u64, ProjectSummary, WorkspaceId, Workspace), AppError> {
        let handle = self.app_handle()?;
        let (project_id, root, summary, workspace) = {
            let state = handle.state();
            state.available()?;
            let project = state.project()?;
            (
                project.id,
                project.root.clone(),
                project.summary.clone(),
                project.workspace.clone(),
            )
        };
        let workspace_id =
            WorkspaceId::parse(&format!("project-{project_id}")).map_err(AppError::from)?;
        let mut projects = self
            .projects
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        projects
            .entry(project_id)
            .or_insert_with(|| ProjectWorkspaceContext {
                workspace_id: workspace_id.clone(),
                session_store: Arc::new(WorkspaceSessionStore::new(
                    root.clone(),
                    workspace_id.clone(),
                )),
                root,
                sessions: Vec::new(),
            });
        Ok((project_id, summary, workspace_id, workspace))
    }

    pub(crate) fn runtime(&self) -> &AgentRuntime {
        &self.runtime
    }

    pub(crate) async fn start_automations(&self) -> Result<(), AppError> {
        self.automations_started
            .get_or_try_init(|| async {
                self.runtime
                    .start_automations()
                    .await
                    .map_err(AppError::from)
            })
            .await?;
        Ok(())
    }

    pub(crate) async fn close_session_by_file(
        &self,
        project_id: u64,
        file: &SessionFile,
    ) -> Result<(), AppError> {
        let handle = {
            let mut projects = self
                .projects
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            projects.get_mut(&project_id).and_then(|context| {
                context
                    .sessions
                    .iter()
                    .position(|session| session.file() == file)
                    .map(|position| context.sessions.remove(position))
            })
        };
        let Some(handle) = handle else {
            return Ok(());
        };
        match self.runtime.close_session(&handle).await {
            Ok(()) | Err(AgentError::SessionNotFound) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn verify_session_project(
        &self,
        session: &SessionHandle,
    ) -> Result<(u64, ProjectSummary, Workspace), AppError> {
        let (project_id, summary, workspace_id, workspace) = self.ensure_current_project()?;
        if session.workspace() != &workspace_id {
            return Err(AgentError::SessionNotFound.into());
        }
        Ok((project_id, summary, workspace))
    }

    pub(crate) fn track_session(&self, project_id: u64, session: &SessionHandle) {
        let mut projects = self
            .projects
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(context) = projects.get_mut(&project_id)
            && !context.sessions.iter().any(|existing| existing == session)
        {
            context.sessions.push(session.clone());
        }
    }

    async fn bind_and_start_run(
        &self,
        project_id: u64,
        project_summary: ProjectSummary,
        session: SessionHandle,
        run_handle: RunHandle,
        prompt_help: Option<PromptHelpRunContext>,
        send_cancel: Option<CancellationToken>,
    ) -> Result<TaskHandle<AgentOutput>, AppError> {
        let handle = self.app_handle()?;
        let run_id = run_handle.id().clone();
        let prompt_help = prompt_help.or_else(|| prompt_help_run_context(&handle, &session, None));
        let scope = run_handle.scope();
        let on_cancel = {
            let runtime = self.runtime.clone();
            let runtime_handle = handle.0.runtime.clone();
            let run_id = run_id.clone();
            Arc::new(move || {
                let runtime = runtime.clone();
                let run_id = run_id.clone();
                runtime_handle.spawn(async move {
                    if let Err(error) = runtime.stop(&run_id).await {
                        logging::debug!(error.code = error.code(), "app.agent_run_stop_skipped");
                    }
                });
            }) as Arc<dyn Fn() + Send + Sync>
        };
        let descriptor = TaskDescriptor::new(TaskType::AgentRun).with_source(TaskSource::project(
            project_id,
            project_summary.name().to_owned(),
        ));
        let registration = handle.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            descriptor,
            Some(on_cancel),
        );
        let migration_source = self.runs.migration_source_for(session.file());
        self.runs.insert(ActiveRunBinding {
            run_id: run_id.clone(),
            project_id,
            project_summary,
            task_id: registration.task_id.clone(),
            execution_id: registration.execution_id,
            session: session.clone(),
            scope,
            migration_source,
            prompt_help,
        });
        let watcher = if cfg!(target_os = "macos") {
            self.runtime
                .subscribe(&session)
                .await
                .ok()
                .map(|(_, stream)| {
                    let handle = handle.clone();
                    handle.0.runtime.spawn(watch_command_tool_completions(
                        handle.clone(),
                        project_id,
                        run_id.clone(),
                        stream,
                    ))
                })
        } else {
            None
        };
        if send_cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            registration.cancel.cancel();
        }
        if registration.cancel.is_cancelled() {
            if let Some(task) = watcher {
                task.abort();
            }
            if let Err(error) = self.runtime.stop(&run_id).await {
                logging::debug!(
                    error.code = error.code(),
                    "app.pre_start_agent_run_stop_skipped"
                );
            }
            self.runs.remove(&run_id);
            self.temporaries.remove_run(&run_id);
            handle.finish_task_execution(
                &registration.task_id,
                registration.execution_id,
                TaskState::Cancelled,
            );
            let (result_tx, result_rx) = oneshot::channel();
            let task_handle = handle.make_task_handle(&registration, result_rx);
            drop(result_tx.send(Ok(AgentOutput {
                run_id,
                session,
                outcome: RunOutcome::Cancelled,
            })));
            return Ok(task_handle);
        }
        if let Err(error) = run_handle.start() {
            if let Some(task) = watcher {
                task.abort();
            }
            self.runs.remove(&run_id);
            self.temporaries.remove_run(&run_id);
            let app_err: AppError = error.into();
            handle.finish_task_execution(
                &registration.task_id,
                registration.execution_id,
                TaskState::Failed(app_err.clone()),
            );
            return Err(app_err);
        }
        handle.update_task_state(
            &registration.task_id,
            registration.execution_id,
            TaskState::Running,
            None,
        );
        let (result_tx, result_rx) = oneshot::channel();
        let task_handle = handle.make_task_handle(&registration, result_rx);
        let completion = run_handle.completion();
        let runs = Arc::clone(&self.runs);
        let temporaries = Arc::clone(&self.temporaries);
        let task_id = registration.task_id;
        let execution_id = registration.execution_id;
        let runtime_handle = handle.0.runtime.clone();
        runtime_handle.spawn(async move {
            let outcome =
                normalize_cancelled_outcome(&handle, &task_id, project_id, completion.await);
            if let Some(task) = watcher {
                let abort_handle = task.abort_handle();
                if tokio::time::timeout(std::time::Duration::from_secs(2), task)
                    .await
                    .is_err()
                {
                    abort_handle.abort();
                }
            }
            runs.remove(&run_id);
            temporaries.remove_run(&run_id);
            handle.finish_task_execution(
                &task_id,
                execution_id,
                task_state_for_run(&handle, &task_id, &outcome),
            );
            drop(result_tx.send(Ok(AgentOutput {
                run_id,
                session,
                outcome,
            })));
        });
        Ok(task_handle)
    }
}

impl AgentLifecycle for AgentManager {
    fn on_project_closed(&self, project_id: u64) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.runs.clear_migration_sources();
            let run_ids = self.runs.runs_for_project(project_id);
            for run_id in run_ids {
                if let Err(error) = self.runtime.stop(&run_id).await {
                    logging::debug!(
                        error.code = error.code(),
                        "app.agent_run_stop_on_close_skipped"
                    );
                }
                self.runs.remove(&run_id);
                self.temporaries.remove_run(&run_id);
            }
            let sessions = {
                let mut projects = self
                    .projects
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                projects
                    .remove(&project_id)
                    .map(|context| context.sessions)
                    .unwrap_or_default()
            };
            for session in sessions {
                if let Err(error) = self.runtime.close_session(&session).await {
                    logging::debug!(
                        error.code = error.code(),
                        "app.agent_session_close_on_project_close_skipped"
                    );
                }
            }
        })
    }

    fn on_shutdown(&self) -> PortFuture<'_, ()> {
        Box::pin(async move {
            if let Err(error) = self.runtime.stop_automations(Duration::from_secs(2)).await {
                logging::debug!(error.code = error.code(), "app.automation_shutdown_skipped");
            }
            let run_ids = self.runs.all_run_ids();
            for run_id in run_ids {
                if let Err(error) = self.runtime.stop(&run_id).await {
                    logging::debug!(
                        error.code = error.code(),
                        "app.agent_run_stop_on_shutdown_skipped"
                    );
                }
                self.runs.remove(&run_id);
            }
            self.temporaries.clear();
            let all_sessions: Vec<SessionHandle> = {
                let mut projects = self
                    .projects
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                projects
                    .drain()
                    .flat_map(|(_, context)| context.sessions)
                    .collect()
            };
            for session in all_sessions {
                if let Err(error) = self.runtime.close_session(&session).await {
                    logging::debug!(
                        error.code = error.code(),
                        "app.agent_session_close_on_shutdown_skipped"
                    );
                }
            }
        })
    }
}

fn is_completed_tool_status(status: ToolStatus) -> bool {
    match status {
        ToolStatus::Running => false,
        ToolStatus::Success | ToolStatus::Error | ToolStatus::Interrupted => true,
    }
}

async fn watch_command_tool_completions(
    handle: AppHandle,
    project_id: u64,
    run_id: RunId,
    mut stream: EventStream,
) {
    while let Some(delivery) = stream.next().await {
        match delivery {
            SessionDelivery::Event { event, .. } => match event {
                AgentEvent::Tool { call, .. }
                    if (call.name == "exec_command" || call.name == "write_stdin")
                        && is_completed_tool_status(call.status) =>
                {
                    refresh_project_after_command(&handle, project_id).await;
                }
                AgentEvent::Done {
                    run_id: done_run_id,
                    ..
                } if done_run_id == run_id => {
                    break;
                }
                _ => {}
            },
            SessionDelivery::ResyncRequired => {
                refresh_project_after_command(&handle, project_id).await;
                break;
            }
            _ => {}
        }
    }
}

fn normalize_cancelled_outcome(
    handle: &AppHandle,
    task_id: &TaskId,
    project_id: u64,
    outcome: RunOutcome,
) -> RunOutcome {
    let project_changed =
        handle.state().project.as_ref().map(|project| project.id) != Some(project_id);
    let cancelled = handle
        .task(task_id)
        .is_some_and(|snapshot| snapshot.cancellation_requested());
    if (project_changed || cancelled) && is_session_missing(&outcome) {
        RunOutcome::Cancelled
    } else {
        outcome
    }
}

fn is_session_missing(outcome: &RunOutcome) -> bool {
    match outcome {
        RunOutcome::Failed(AgentError::SessionNotFound)
        | RunOutcome::ResultUnknown(AgentError::SessionNotFound) => true,
        RunOutcome::ResultUnknown(AgentError::ToolResultUnknown(message)) => {
            message == "agent.session_not_found"
        }
        _ => false,
    }
}

fn task_state_for_run(_handle: &AppHandle, _task_id: &TaskId, outcome: &RunOutcome) -> TaskState {
    run_outcome_to_task_state(outcome)
}

fn run_outcome_to_task_state(outcome: &RunOutcome) -> TaskState {
    match outcome {
        RunOutcome::Completed => TaskState::Succeeded,
        RunOutcome::Cancelled => TaskState::Cancelled,
        RunOutcome::Interrupted => TaskState::Interrupted,
        RunOutcome::ResultUnknown(error) => TaskState::ResultUnknown(error.clone().into()),
        RunOutcome::Failed(error) | RunOutcome::Limited(error) => {
            TaskState::Failed(error.clone().into())
        }
        _ => TaskState::Failed(app_error("agent.run_failed")),
    }
}

async fn inline_text_attachments(
    workspace: &Workspace,
    mut message: UserMessage,
) -> Result<UserMessage, AppError> {
    if message.attachments.is_empty() {
        return Ok(message);
    }
    let mut kept = Vec::new();
    let mut inlined_sections = Vec::new();
    for attachment in message.attachments {
        if is_plain_text_attachment(&attachment) {
            let path = WorkspacePath::parse(attachment.path())
                .map_err(|_| AppError::from(AgentError::AttachmentInvalid))?;
            let content = workspace
                .read_limited(
                    &path,
                    MAX_INLINE_TEXT_BYTES as u64,
                    &CancellationToken::new(),
                )
                .await
                .map_err(|error| match error {
                    WorkspaceError::FileTooLarge => AppError::from(AgentError::AttachmentInvalid),
                    _ => AppError::from(AgentError::AttachmentReadFailed),
                })?;
            let (bytes, _) = content.into_parts();
            let text = String::from_utf8(bytes)
                .map_err(|_| AppError::from(AgentError::AttachmentInvalid))?;
            let stripped = text.strip_prefix('\u{feff}').unwrap_or(&text);
            if stripped.chars().count() > MAX_INLINE_TEXT_CHARS {
                return Err(AgentError::AttachmentInvalid.into());
            }
            inlined_sections.push(format!(
                "<attachment name=\"{}\">\n{}\n</attachment>",
                attachment.name(),
                stripped
            ));
        } else {
            kept.push(attachment);
        }
    }
    if !inlined_sections.is_empty() {
        if !message.content.is_empty() {
            message.content.push_str("\n\n");
        }
        message.content.push_str(&inlined_sections.join("\n\n"));
    }
    message.attachments = kept;
    Ok(message)
}

fn is_plain_text_attachment(attachment: &Attachment) -> bool {
    let mime = attachment.mime_type().to_ascii_lowercase();
    mime.starts_with("text/")
        || mime == "application/json"
        || mime == "application/xml"
        || mime == "application/javascript"
        || mime == "application/x-yaml"
}

impl AppHandle {
    pub async fn open_agent_session(
        &self,
        file: Option<SessionFile>,
    ) -> Result<SessionHandle, AppError> {
        let target = match file {
            Some(file) => AgentSessionTarget::Existing(file),
            None => AgentSessionTarget::Current,
        };
        self.request_agent_session(target).await
    }

    pub async fn create_agent_session(&self) -> Result<SessionHandle, AppError> {
        self.request_agent_session(AgentSessionTarget::New).await
    }

    pub async fn fork_agent_session(
        &self,
        source: &SessionHandle,
        entry_id: &str,
        point: ForkPoint,
    ) -> Result<ForkedSession, AppError> {
        let handle = self.clone();
        let source = source.clone();
        let entry_id = entry_id.to_owned();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, _, _) = manager.verify_session_project(&source)?;
            let forked = manager
                .runtime()
                .fork_session(&source, &entry_id, point)
                .await
                .map_err(AppError::from)?;
            manager.track_session(project_id, &forked.session);
            Ok(forked)
        })
        .await
    }

    pub async fn fork_agent_session_at_end(
        &self,
        file: &SessionFile,
    ) -> Result<ForkedSession, AppError> {
        let source = self.open_agent_session(Some(file.clone())).await?;
        let handle = self.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, _, _) = manager.verify_session_project(&source)?;
            let forked = manager
                .runtime()
                .fork_session_at_end(&source)
                .await
                .map_err(AppError::from)?;
            manager.track_session(project_id, &forked.session);
            Ok(forked)
        })
        .await
    }

    pub async fn rename_agent_session(
        &self,
        file: &SessionFile,
        name: &str,
    ) -> Result<SessionSnapshot, AppError> {
        let handle = self.clone();
        let file = file.clone();
        let name = name.to_owned();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, _, workspace_id, _) = manager.ensure_current_project()?;
            let sessions = manager.runtime().list_sessions(&workspace_id).await?;
            let Some(summary) = sessions.iter().find(|session| session.file == file) else {
                return Err(app_error("app.not_found"));
            };
            if summary.running {
                return Err(app_error("app.session_running"));
            }
            if summary.readonly {
                return Err(AgentError::SessionInvalid.into());
            }
            let session = manager
                .runtime
                .open_session(workspace_id, Some(file))
                .await
                .map_err(AppError::from)?;
            manager.track_session(project_id, &session);
            let outcome = manager
                .runtime
                .apply(
                    &session,
                    AgentCommand::Rename {
                        name,
                        expected: None,
                    },
                )
                .await
                .map_err(AppError::from)?;
            match outcome {
                CommandOutcome::SessionChanged(snapshot) => Ok(snapshot),
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }

    async fn request_agent_session(
        &self,
        target: AgentSessionTarget,
    ) -> Result<SessionHandle, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, _, workspace_id, _) = manager.ensure_current_project()?;
            let session = match target {
                AgentSessionTarget::Current => {
                    manager.runtime.open_session(workspace_id, None).await
                }
                AgentSessionTarget::Existing(file) => {
                    manager.runtime.open_session(workspace_id, Some(file)).await
                }
                AgentSessionTarget::New => manager.runtime.create_session(workspace_id).await,
            }
            .map_err(AppError::from)?;
            manager.track_session(project_id, &session);
            if let Some(source) = handle.restore_migration_source(&session).await {
                manager.set_migration_source(session.file().clone(), source);
            }
            Ok(session)
        })
        .await
    }

    pub async fn subscribe_agent_session(
        &self,
        session: &SessionHandle,
    ) -> Result<(SessionSnapshot, EventStream), AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            manager
                .runtime
                .subscribe(&session)
                .await
                .map_err(AppError::from)
        })
        .await
    }

    pub async fn agent_queue(&self, session: &SessionHandle) -> Result<AgentQueue, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            manager
                .runtime
                .queue(&session)
                .await
                .map_err(AppError::from)
        })
        .await
    }

    pub async fn edit_agent_queue(
        &self,
        session: &SessionHandle,
        command: QueueCommand,
    ) -> Result<QueueOutcome, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            manager
                .runtime
                .edit_queued(&session, command)
                .await
                .map_err(AppError::from)
        })
        .await
    }

    pub async fn stop_agent_run(&self, run_id: RunId) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.runtime.stop(&run_id).await.map_err(AppError::from)
        })
        .await
    }

    pub async fn send_agent_message(
        &self,
        request: AgentMessage,
    ) -> Result<TaskHandle<AgentOutput>, AppError> {
        self.send_agent_message_cancellable(request, CancellationToken::new())
            .await
    }

    pub async fn send_agent_message_cancellable(
        &self,
        request: AgentMessage,
        cancel: CancellationToken,
    ) -> Result<TaskHandle<AgentOutput>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            if cancel.is_cancelled() {
                return Err(AppError::from(AgentError::Cancelled));
            }
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, project_summary, workspace) =
                manager.verify_session_project(request.session())?;
            let mut message =
                inline_text_attachments(&workspace, request.message().clone()).await?;
            let prompt_help_node = request
                .session()
                .file()
                .prompt_help_node()
                .map(str::to_owned);
            let (context, run_prompt_help) = if let Some(node_id) = prompt_help_node {
                let node = SymbolId::parse(&node_id)
                    .map_err(|_| app_error("app.prompt_help_target_missing"))?;
                let semantic_snapshot = handle.semantic_snapshot()?;
                let Some(row) =
                    crate::prompt_help::prompt_help_row(semantic_snapshot.core(), &node)
                else {
                    return Err(app_error("app.prompt_help_target_missing"));
                };
                if row.category() != SymbolCategory::GenerationNode {
                    return Err(app_error("app.prompt_help_target_missing"));
                }
                if row.generation_locked() {
                    return Err(app_error("app.prompt_help_target_locked"));
                }
                let (session_snapshot, _stream) = manager
                    .runtime()
                    .subscribe(request.session())
                    .await
                    .map_err(AppError::from)?;
                if session_snapshot.running {
                    return Err(AgentError::RunActive.into());
                }
                let turn = match request.prompt_help() {
                    Some(turn) => {
                        if turn.node() != &node {
                            return Err(app_error("app.prompt_help_target_missing"));
                        }
                        turn.clone()
                    }
                    None => PromptHelpTurn::new(
                        node.clone(),
                        row.generation_prompt().unwrap_or_default().to_owned(),
                        PromptHelpIntent::Refine,
                    ),
                };
                let frozen = build_frozen_context(
                    &handle,
                    &node,
                    &mut message,
                    &turn,
                    &semantic_snapshot,
                    &session_snapshot,
                )
                .await?;
                let binding = PromptHelpRunContext {
                    node,
                    base_prompt: turn.live_prompt().to_owned(),
                };
                (Some(frozen), Some(binding))
            } else {
                (None, None)
            };
            let outcome = manager
                .runtime()
                .send_with_context_cancellable(
                    request.session(),
                    message,
                    request.options().clone(),
                    context,
                    cancel.clone(),
                )
                .await
                .map_err(AppError::from)?;
            if cancel.is_cancelled() {
                return Err(AppError::from(AgentError::Cancelled));
            }
            match outcome {
                SendOutcome::Prepared(run_handle) => {
                    let task = manager
                        .bind_and_start_run(
                            project_id,
                            project_summary,
                            request.session().clone(),
                            run_handle,
                            run_prompt_help,
                            Some(cancel.clone()),
                        )
                        .await?;
                    if cancel.is_cancelled() {
                        task.cancel();
                        return Err(AppError::from(AgentError::Cancelled));
                    }
                    Ok(task)
                }
                SendOutcome::Queued { run_id, .. } => {
                    let descriptor = TaskDescriptor::new(TaskType::AgentRun).with_source(
                        TaskSource::project(project_id, project_summary.name().to_owned()),
                    );
                    let registration = handle.register_task_with(
                        TaskId::new(),
                        Some(project_id),
                        TaskState::Succeeded,
                        descriptor,
                        None,
                    );
                    let (tx, rx) = oneshot::channel();
                    let task_handle = handle.make_task_handle(&registration, rx);
                    drop(tx.send(Ok(AgentOutput {
                        run_id,
                        session: request.session().clone(),
                        outcome: RunOutcome::Completed,
                    })));
                    Ok(task_handle)
                }
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }

    pub async fn apply_agent_command(
        &self,
        session: &SessionHandle,
        command: AgentCommand,
    ) -> Result<AgentCommandResult, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, project_summary, _) = manager.verify_session_project(&session)?;
            let outcome = manager
                .runtime
                .apply(&session, command)
                .await
                .map_err(AppError::from)?;
            match outcome {
                CommandOutcome::SessionChanged(snapshot) => {
                    Ok(AgentCommandResult::SessionChanged(snapshot))
                }
                CommandOutcome::Branched(branched) => {
                    manager.track_session(project_id, &branched);
                    Ok(AgentCommandResult::Branched(branched))
                }
                CommandOutcome::Prepared(run_handle) => {
                    let task = manager
                        .bind_and_start_run(
                            project_id,
                            project_summary,
                            session,
                            run_handle,
                            None,
                            None,
                        )
                        .await?;
                    Ok(AgentCommandResult::Started(task))
                }
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }

    pub async fn set_agent_session_context_limit(
        &self,
        session: &SessionHandle,
        limit: ContextLimit,
    ) -> Result<SessionSnapshot, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            let outcome = manager
                .runtime
                .apply(&session, AgentCommand::SetContextLimit { limit })
                .await
                .map_err(AppError::from)?;
            match outcome {
                CommandOutcome::SessionChanged(snapshot) => Ok(snapshot),
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }
}

fn resolve_child_scope(parent: ToolScope) -> ToolScope {
    match parent {
        ToolScope::Scheduled => ToolScope::Scheduled,
        ToolScope::PromptHelp => ToolScope::PromptHelp,
        ToolScope::Main | ToolScope::Child => ToolScope::Child,
        _ => ToolScope::Child,
    }
}

fn resolve_bound_scope(
    scope: ToolScope,
    scheduled: bool,
    has_prompt_help_node: bool,
) -> ToolScope {
    match scope {
        _ if scheduled => ToolScope::Scheduled,
        ToolScope::Scheduled => ToolScope::Scheduled,
        _ if has_prompt_help_node => ToolScope::PromptHelp,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_lost_while_saving_counts_as_missing() {
        assert!(is_session_missing(&RunOutcome::Failed(
            AgentError::SessionNotFound
        )));
        assert!(is_session_missing(&RunOutcome::ResultUnknown(
            AgentError::SessionNotFound
        )));
        assert!(!is_session_missing(&RunOutcome::Failed(
            AgentError::RunFailed
        )));
        assert!(!is_session_missing(&RunOutcome::Completed));
    }

    #[test]
    fn scheduled_scope_is_not_overwritten_by_prompt_help_node() {
        assert_eq!(
            resolve_bound_scope(ToolScope::Scheduled, false, true),
            ToolScope::Scheduled
        );
        assert_eq!(
            resolve_bound_scope(ToolScope::Main, false, true),
            ToolScope::PromptHelp
        );
        assert_eq!(
            resolve_bound_scope(ToolScope::Main, false, false),
            ToolScope::Main
        );
    }

    #[test]
    fn unattended_runs_bind_as_scheduled_for_every_source_scope() {
        for scope in [ToolScope::Main, ToolScope::Child, ToolScope::Scheduled] {
            assert_eq!(
                resolve_bound_scope(scope, true, false),
                ToolScope::Scheduled
            );
        }
    }

    #[test]
    fn prompt_help_subagent_does_not_escalate_to_child() {
        assert_eq!(
            resolve_child_scope(ToolScope::PromptHelp),
            ToolScope::PromptHelp
        );
        assert_eq!(
            resolve_child_scope(ToolScope::Scheduled),
            ToolScope::Scheduled
        );
        assert_eq!(resolve_child_scope(ToolScope::Main), ToolScope::Child);
    }
}
