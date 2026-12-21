use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use futures::future::{Either, join_all, select};
use serde_json::{Value, json};

use crate::contracts::{
    AgentError, AgentEvent, ApprovalDecision, ApprovalRequest, ContextLimit, InternalRun,
    ModelResolveRequest, ModelSelection, PeerMessageView, QuestionAnswer, QuestionField,
    QuestionOption, QuestionRequest, QuestionSink, RemoteTeamReply, RemoteTeamRequest, ReportView,
    RunOptions,
    RunOutcome, RunSource, SessionDelivery, SessionFile, SessionHandle, SessionMessageRole,
    SubAgentStatus, SubAgentView, TeamDefinition, TeamSummary, ToolContent, ToolContext, ToolError,
    ToolOutput, ToolStatus, ToolUpdate, UserMessage, WorkspaceId, usage_from_value, usage_to_value,
};
use crate::modes;
use crate::runtime::{
    RunAdmissionMode, RunKind, RuntimeInner, SessionKey, SessionOpenRequest, SessionState,
    build_snapshot,
};
use crate::session::{SessionDocument, SubAgentRecord, new_session_document, now_iso};
use crate::team;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) struct PlanTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
}

impl crate::contracts::Tool for PlanTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "exit_plan_mode",
            "Use only in plan mode. Submit a complete plan starting with a Markdown level-1 heading and wait for user approval; if the user asks to continue planning, revise the plan from their feedback and submit it again.",
            json!({
                "type": "object",
                "properties": {
                    "plan": {"type": "string", "minLength": 1, "maxLength": 64000}
                },
                "required": ["plan"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("Submit a plan for user review")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            if !lock(&self.state.document).document.plan_active() {
                return Err(ToolError::Failed("当前对话未开启计划模式".to_owned()));
            }
            let plan = call
                .arguments
                .get("plan")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|plan| !plan.is_empty() && plan.chars().count() <= 64000)
                .ok_or_else(|| ToolError::InvalidArguments("plan".to_owned()))?;
            if !plan
                .lines()
                .next()
                .is_some_and(|line| line.trim_start().starts_with('#') && line.trim().len() > 1)
            {
                return Err(ToolError::InvalidArguments(
                    "plan 须以 Markdown 一级标题开头".to_owned(),
                ));
            }
            let mut decision = QuestionField::new("decision", "评审结果", "radio");
            decision.options = vec![
                QuestionOption::new("approve", ""),
                QuestionOption::new("reject", ""),
            ];
            decision.required = true;
            let feedback = QuestionField::new("feedback", "反馈", "textarea");
            let request = QuestionRequest::new(
                context.run_id.clone(),
                context.session.clone(),
                "计划评审",
                plan.to_owned(),
            )
            .with_tool_call(call.call_id.clone())
            .with_fields(vec![decision, feedback]);
            let answer = context
                .questions
                .ask(request, context.cancel.clone())
                .await
                .map_err(|error| match error {
                    AgentError::Cancelled => ToolError::Cancelled,
                    other => ToolError::Failed(other.code().to_owned()),
                })?;
            if answer.values.get("decision").and_then(Value::as_str) != Some("approve") {
                let feedback = answer
                    .values
                    .get("feedback")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                return Err(ToolError::Failed(if feedback.is_empty() {
                    "该计划尚未获批，请修订计划后重新提交。".to_owned()
                } else {
                    format!("用户要求继续规划。反馈：{feedback}")
                }));
            }
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let plan_state = inner
                .commit(&self.state, |document| {
                    modes::save_plan(document, false, &timestamp)
                })
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            self.state.publish(AgentEvent::Plan(plan_state));
            Ok(crate::contracts::ToolOutput::text(
                "用户已批准此计划，计划模式已关闭。请开始执行获批的计划。",
            ))
        })
    }
}

pub(crate) struct GoalGetTool {
    pub(crate) state: Arc<SessionState>,
}

impl crate::contracts::Tool for GoalGetTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "getGoal",
            "Read the current main conversation's goal, status, automatic run count, and references.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Parallel)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        _call: crate::contracts::ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let goal = modes::read_goal(
                &lock(&self.state.document).document,
                self.state.is_running(),
            );
            Ok(crate::contracts::ToolOutput::text(
                serde_json::to_string(&goal).unwrap_or_else(|_| "null".to_owned()),
            ))
        })
    }
}

pub(crate) struct GoalUpdateTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
}

impl crate::contracts::Tool for GoalUpdateTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "updateGoal",
            "Within an automatic goal round, mark status completed when completion has been verified, or blocked with reason when a concrete obstacle prevents progress. Use the id and revision of this round's goal.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "revision": {"type": "integer"},
                    "status": {"type": "string", "enum": ["completed", "blocked"]},
                    "reason": {"type": "string", "maxLength": 4000}
                },
                "required": ["id", "revision", "status"],
                "additionalProperties": false
            }),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::Mutating)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let id = call
                .arguments
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("id".to_owned()))?;
            let revision = call
                .arguments
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| ToolError::InvalidArguments("revision".to_owned()))?;
            let status = match call
                .arguments
                .get("status")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("status".to_owned()))?
            {
                "completed" => crate::contracts::GoalStatus::Completed,
                "blocked" => crate::contracts::GoalStatus::Blocked,
                _ => return Err(ToolError::InvalidArguments("status".to_owned())),
            };
            let reason = call.arguments.get("reason").and_then(Value::as_str);
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let goal = inner
                .commit(&self.state, |document| {
                    modes::update_goal(document, id, revision, status, reason, &timestamp)
                })
                .await
                .map_err(|error| match error {
                    AgentError::GoalConflict => ToolError::Failed("目标已变化".to_owned()),
                    other => ToolError::Failed(other.code().to_owned()),
                })?;
            self.state.publish(AgentEvent::Goal(Some(goal.clone())));
            Ok(crate::contracts::ToolOutput::text(
                serde_json::to_string(&goal).unwrap_or_else(|_| "null".to_owned()),
            ))
        })
    }
}

#[derive(Clone, Debug)]
struct SubAgentTask {
    name: String,
    task: String,
    team: Option<String>,
    task_id: Option<String>,
    context_id: Option<String>,
    background: bool,
}

#[derive(Clone)]
struct TaskOutcome {
    name: String,
    file: Option<SessionFile>,
    run_id: Option<types::RunId>,
    status: SubAgentStatus,
    result: String,
    task_id: Option<String>,
    context_id: Option<String>,
    usage: providers::TokenUsage,
}

impl TaskOutcome {
    fn running(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            file: None,
            run_id: None,
            status: SubAgentStatus::Running,
            result: "准备执行".to_owned(),
            task_id: None,
            context_id: None,
            usage: providers::TokenUsage::default(),
        }
    }

    fn to_value(&self) -> Value {
        let mut value = json!({
            "name": self.name,
            "status": subagent_status_name(self.status),
            "result": self.result,
        });
        if let Some(file) = &self.file {
            value["file"] = json!(file);
        }
        if let Some(run_id) = &self.run_id {
            value["runId"] = json!(run_id.to_string());
        }
        if let Some(task_id) = &self.task_id {
            value["taskId"] = json!(task_id);
        }
        if let Some(context_id) = &self.context_id {
            value["contextId"] = json!(context_id);
        }
        value
    }
}

fn subagent_status_name(status: SubAgentStatus) -> &'static str {
    match status {
        SubAgentStatus::Running => "running",
        SubAgentStatus::Completed => "completed",
        SubAgentStatus::Error => "error",
        SubAgentStatus::Limited => "limited",
        SubAgentStatus::Cancelled => "cancelled",
        SubAgentStatus::InputRequired => "inputRequired",
    }
}

fn task_error(name: &str, error: AgentError) -> TaskOutcome {
    let status = match error {
        AgentError::Cancelled => SubAgentStatus::Cancelled,
        _ => SubAgentStatus::Error,
    };
    TaskOutcome {
        name: name.to_owned(),
        file: None,
        run_id: None,
        status,
        result: error.code().to_owned(),
        task_id: None,
        context_id: None,
        usage: providers::TokenUsage::default(),
    }
}

fn team_name_valid(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    name.len() <= 96
        && first.is_ascii_lowercase()
        && characters.all(|character| character.is_ascii_alphanumeric())
}

fn optional_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<&'a str>, ToolError> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => {
            let trimmed = value.trim();
            if trimmed.is_empty() || trimmed.chars().count() > max {
                Err(ToolError::InvalidArguments(key.to_owned()))
            } else {
                Ok(Some(trimmed))
            }
        }
        Some(_) => Err(ToolError::InvalidArguments(key.to_owned())),
    }
}

fn parse_spawn_task(arguments: &Value) -> Result<SubAgentTask, ToolError> {
    let object = arguments
        .as_object()
        .ok_or_else(|| ToolError::InvalidArguments("task".to_owned()))?;
    let task = object
        .get("task")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|task| !task.is_empty() && task.chars().count() <= 24000)
        .ok_or_else(|| ToolError::InvalidArguments("task".to_owned()))?;
    let name = match optional_string(object, "name", 80)? {
        Some(name) => name.to_owned(),
        None => task_name(task),
    };
    let team = match object.get("team") {
        None => None,
        Some(Value::String(value)) => {
            let value = value.trim();
            if value.is_empty() || !team_name_valid(value) {
                return Err(ToolError::InvalidArguments("team".to_owned()));
            }
            Some(value.to_owned())
        }
        Some(_) => return Err(ToolError::InvalidArguments("team".to_owned())),
    };
    let task_id = optional_string(object, "taskId", 512)?.map(str::to_owned);
    let context_id = optional_string(object, "contextId", 512)?.map(str::to_owned);
    let background = match object.get("background") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(ToolError::InvalidArguments("background".to_owned())),
    };
    Ok(SubAgentTask {
        name,
        task: task.to_owned(),
        team,
        task_id,
        context_id,
        background,
    })
}

fn task_name(task: &str) -> String {
    let name = task
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(80)
        .collect::<String>();
    if name.is_empty() {
        "agent".to_owned()
    } else {
        name
    }
}

pub(crate) struct SpawnAgentTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
    pub(crate) selection: ModelSelection,
}

impl crate::contracts::Tool for SpawnAgentTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "spawn_agent",
            "Create and run a sub-agent. Omit team to create a general sub-agent that can continue the conversation; specify an installed team to run as that team's entry member role, or a remote team to call through the remote connection. Returns file, status and result; when waiting for more input, returns inputRequired with the original taskId and contextId.",
            json!({
                "type": "object",
                "properties": {
                    "task": {"type": "string", "minLength": 1, "maxLength": 24000},
                    "team": {"type": "string", "minLength": 1, "maxLength": 96},
                    "taskId": {"type": "string", "minLength": 1, "maxLength": 512},
                    "contextId": {"type": "string", "minLength": 1, "maxLength": 512},
                    "name": {"type": "string", "minLength": 1, "maxLength": 80},
                    "background": {"type": "boolean"}
                },
                "required": ["task"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("Create a sub-agent or team entry member to execute a task")
        .with_guideline("Complete simple tasks directly; when delegating, provide necessary context and real authorization. Parallel tasks must not modify the same file or canvas; agree on how to collaborate before exchanging information.")
        .with_guideline("Delegation does not expand permissions or compute-spending authorization. A remote team receives the task text; send only what is necessary to complete the task and approved to share.")
        .with_guideline("Verify results and status; inputRequired means more input is needed, so continue that remote team with the original taskId and contextId. To dispatch multiple sub-agents concurrently in the background, pass background=true and gather them with wait_agent. Errors, cancellation, and limits are not completion; do not automatically retry tasks that may already have caused side effects.")
        .with_execution_mode(crate::contracts::ExecutionMode::Parallel)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let task = parse_spawn_task(&call.arguments)?;
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let summaries = if task.team.is_some() {
                inner
                    .dependencies
                    .teams
                    .list(workspace.clone(), context.cancel.clone())
                    .await
                    .map_err(|error| ToolError::Failed(error.code().to_owned()))?
            } else {
                Vec::new()
            };
            context.progress(
                ToolUpdate::new(vec![ToolContent::Text(
                    json!({"tasks": [TaskOutcome::running(&task.name).to_value()]}).to_string(),
                )])
                .with_details(json!({})),
            );
            let outcome = execute_subagent_task(
                inner,
                self.state.clone(),
                self.run_id.clone(),
                self.selection.clone(),
                task,
                summaries,
                context,
            )
            .await;
            let mut usage = providers::TokenUsage::default();
            team::add_usage(&mut usage, outcome.usage.clone());
            let mut value = outcome.to_value();
            value["usage"] = usage_to_value(&usage);
            Ok(ToolOutput::text(value.to_string())
                .with_details(json!({}))
                .with_usage(usage))
        })
    }
}

async fn execute_subagent_task(
    inner: Arc<RuntimeInner>,
    state: Arc<SessionState>,
    parent_run_id: types::RunId,
    selection: ModelSelection,
    task: SubAgentTask,
    summaries: Vec<TeamSummary>,
    context: ToolContext,
) -> TaskOutcome {
    let name = task.name.clone();
    match &task.team {
        Some(team_name) => {
            let Some(summary) = summaries.iter().find(|summary| &summary.name == team_name) else {
                return task_error(
                    &name,
                    AgentError::InvalidCommand("team_not_found".to_owned()),
                );
            };
            if !summary.enabled {
                return task_error(
                    &name,
                    AgentError::InvalidCommand("team_disabled".to_owned()),
                );
            }
            if !summary.remote && (task.task_id.is_some() || task.context_id.is_some()) {
                return task_error(&name, AgentError::InvalidCommand("team_task_id".to_owned()));
            }
            if summary.remote {
                return run_remote_task(inner, &task, &context).await;
            }
            let definition = match inner
                .dependencies
                .teams
                .load(
                    state.handle.workspace().clone(),
                    team_name.clone(),
                    context.cancel.clone(),
                )
                .await
            {
                Ok(definition) => definition,
                Err(error) => return task_error(&name, error),
            };
            let member = match team::member_spec(&definition, &definition.entry) {
                Ok(member) => member,
                Err(error) => return task_error(&name, error),
            };
            let selection =
                match member_selection(&inner, &selection, &member, &context.cancel).await {
                    Ok(selection) => selection,
                    Err(error) => return task_error(&name, error),
                };
            let prompt = format!(
                "{}\n\nTask:\n{}",
                team::member_prompt(&definition, &member),
                task.task
            );
            match run_child(
                inner,
                state,
                parent_run_id,
                name.clone(),
                member.name,
                task.task.clone(),
                prompt,
                selection,
                context,
                task.background,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(error) => task_error(&name, error),
            }
        }
        None => {
            if task.task_id.is_some() || task.context_id.is_some() {
                return task_error(&name, AgentError::InvalidCommand("team_task_id".to_owned()));
            }
            match run_child(
                inner,
                state,
                parent_run_id,
                name.clone(),
                name.clone(),
                task.task.clone(),
                task.task.clone(),
                selection,
                context,
                task.background,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(error) => task_error(&name, error),
            }
        }
    }
}

async fn member_selection(
    inner: &Arc<RuntimeInner>,
    parent: &ModelSelection,
    member: &team::TeamMemberSpec,
    cancel: &types::CancellationToken,
) -> Result<ModelSelection, AgentError> {
    match (&member.provider_id, &member.model_id) {
        (Some(provider_id), Some(model_id)) => {
            inner
                .dependencies
                .model_resolver
                .resolve(
                    ModelResolveRequest {
                        provider_id: provider_id.clone(),
                        model_id: model_id.clone(),
                        thinking_level: member.thinking_level,
                        protocol: None,
                    },
                    cancel.clone(),
                )
                .await
        }
        (None, None) => {
            let mut selection = parent.clone();
            if let Some(level) = member.thinking_level {
                selection.thinking_level = Some(level);
            }
            Ok(selection)
        }
        _ => Err(AgentError::InvalidCommand("team_member_model".to_owned())),
    }
}

async fn run_remote_task(
    inner: Arc<RuntimeInner>,
    task: &SubAgentTask,
    context: &ToolContext,
) -> TaskOutcome {
    let Some(team_name) = &task.team else {
        return task_error(&task.name, AgentError::InvalidCommand("team".to_owned()));
    };
    context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
        "{}：准备连接远端团队",
        task.name
    ))]));
    let mut request = RemoteTeamRequest::new(team_name.clone(), task.task.clone());
    if let Some(task_id) = &task.task_id {
        request = request.with_task_id(task_id.clone());
    }
    if let Some(context_id) = &task.context_id {
        request = request.with_context_id(context_id.clone());
    }
    let reply = inner
        .dependencies
        .remote_teams
        .send(request, context.cancel.clone())
        .await;
    let outcome = match reply {
        Ok(RemoteTeamReply::Completed { text, usage }) => TaskOutcome {
            name: task.name.clone(),
            file: None,
            run_id: None,
            status: SubAgentStatus::Completed,
            result: limit_result(text),
            task_id: task.task_id.clone(),
            context_id: task.context_id.clone(),
            usage: usage.unwrap_or_default(),
        },
        Ok(RemoteTeamReply::InputRequired {
            task_id,
            context_id,
            question,
        }) => TaskOutcome {
            name: task.name.clone(),
            file: None,
            run_id: None,
            status: SubAgentStatus::InputRequired,
            result: limit_result(question),
            task_id: Some(task_id),
            context_id,
            usage: providers::TokenUsage::default(),
        },
        Ok(RemoteTeamReply::Failed { code }) => TaskOutcome {
            name: task.name.clone(),
            file: None,
            run_id: None,
            status: SubAgentStatus::Error,
            result: code,
            task_id: task.task_id.clone(),
            context_id: task.context_id.clone(),
            usage: providers::TokenUsage::default(),
        },
        Err(AgentError::Cancelled) => TaskOutcome {
            name: task.name.clone(),
            file: None,
            run_id: None,
            status: SubAgentStatus::Cancelled,
            result: "已取消".to_owned(),
            task_id: task.task_id.clone(),
            context_id: task.context_id.clone(),
            usage: providers::TokenUsage::default(),
        },
        Err(error) => task_error(&task.name, error),
    };
    context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
        "{}：{}",
        task.name,
        subagent_status_name(outcome.status)
    ))]));
    outcome
}

fn limit_result(text: String) -> String {
    if text.chars().count() <= 16000 {
        return text;
    }
    let mut limited = text.chars().take(16000).collect::<String>();
    limited.push_str("\n[结果过长，已截断；请读取工作区产物]");
    limited
}

fn inherit_context_limit(
    child: &mut SessionDocument,
    parent_limit: ContextLimit,
    timestamp: &str,
) -> Result<(), AgentError> {
    if parent_limit != ContextLimit::Auto {
        child.append_context_limit_change(parent_limit, timestamp)?;
    }
    Ok(())
}

struct ChildRun {
    inner: Arc<RuntimeInner>,
    parent_state: Arc<SessionState>,
    parent_run_id: types::RunId,
    result_name: String,
    child_run_id: types::RunId,
    record: SubAgentRecord,
    handle: SessionHandle,
    state: Arc<SessionState>,
    before_ids: HashSet<String>,
    started_ms: i64,
}

#[expect(
    clippy::too_many_arguments,
    reason = "child delegation carries the run context explicitly"
)]
async fn run_child(
    inner: Arc<RuntimeInner>,
    parent_state: Arc<SessionState>,
    parent_run_id: types::RunId,
    result_name: String,
    record_name: String,
    task_text: String,
    prompt: String,
    selection: ModelSelection,
    context: ToolContext,
    background: bool,
) -> Result<TaskOutcome, AgentError> {
    let workspace = parent_state.handle.workspace().clone();
    let parent_file = parent_state.handle.file().clone();
    let parent_cwd = lock(&parent_state.document).document.cwd();
    let timestamp = now_iso(inner.dependencies.clock.as_ref());
    let file = SessionFile::new();
    let record = SubAgentRecord {
        file: file.as_str().to_owned(),
        run_id: None,
        parent_file: parent_file.as_str().to_owned(),
        name: record_name,
        task: task_text,
        status: "running".to_owned(),
        result: None,
        provider_id: Some(selection.provider_id.clone()),
        model_id: Some(selection.model_id.clone()),
        thinking_level: selection.thinking_level.map(thinking_level_name),
    };
    let mut child_document = new_session_document(
        uuid::Uuid::new_v4().to_string(),
        parent_cwd,
        timestamp.clone(),
    );
    child_document.set_parent_session(parent_file.as_str());
    child_document.append_subagent_info(&record, &timestamp)?;
    let parent_limit = lock(&parent_state.document).document.context_limit();
    inherit_context_limit(&mut child_document, parent_limit, &timestamp)?;
    let bytes = child_document.encode()?;
    inner
        .dependencies
        .sessions
        .create(workspace.clone(), file.clone(), bytes)
        .await?;
    let child_handle = inner
        .clone()
        .open_session(
            workspace.clone(),
            SessionOpenRequest::Existing(file.clone()),
        )
        .await?;
    let child_state = inner
        .session_state(&child_handle)
        .ok_or(AgentError::RunNotFound)?;
    let first_record = record.clone();
    inner
        .commit(&parent_state, |document| {
            document.append_subagent(&first_record, &timestamp)
        })
        .await?;
    publish_subagent(&parent_state, &record, SubAgentStatus::Running, None, None);
    let before_ids = lock(&child_state.document)
        .document
        .branch()
        .iter()
        .map(|entry| entry.id.clone())
        .collect::<HashSet<_>>();
    let pending_question = Arc::new(Mutex::new(None::<String>));
    let question_notify = Arc::new(tokio::sync::Notify::new());
    let forward_stop = Arc::new(tokio::sync::Notify::new());
    let mut receiver = child_state.events.subscribe();
    let forwarder = {
        let parent_state = parent_state.clone();
        let child_file = file.clone();
        let parent_run_id = parent_run_id.clone();
        let question_notify = question_notify.clone();
        let forward_stop = forward_stop.clone();
        let pending_question = pending_question.clone();
        let result_name = result_name.clone();
        let context = context.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = forward_stop.notified() => break,
                    delivery = receiver.recv() => match delivery {
                        Ok(SessionDelivery::Event { event, .. }) => {
                            match &event {
                                AgentEvent::Question(request) => {
                                    *lock(&pending_question) = Some(request.question.clone());
                                    context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
                                        "{result_name}：{}",
                                        request.question
                                    ))]));
                                    question_notify.notify_one();
                                }
                                AgentEvent::Text { done, .. } => {
                                    if *done {
                                        context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
                                            "{result_name}：正在处理"
                                        ))]));
                                    }
                                }
                                AgentEvent::Tool { call, .. } if call.status == ToolStatus::Running => {
                                    context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
                                        "{result_name}：正在调用 {}",
                                        call.name
                                    ))]));
                                }
                                AgentEvent::Error { error } => {
                                    context.progress(ToolUpdate::new(vec![ToolContent::Text(format!(
                                        "{result_name}：{}",
                                        error.code()
                                    ))]));
                                }
                                _ => {}
                            }
                            parent_state.publish(AgentEvent::SubAgentEvent {
                                file: child_file.clone(),
                                run_id: parent_run_id.clone(),
                                event: Box::new(event),
                            });
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        })
    };
    let child_run_id = types::RunId::new();
    let internal = InternalRun {
        run_id: child_run_id.clone(),
        workspace,
        session: child_handle.clone(),
        source: RunSource::SubAgent {
            parent_run_id: parent_run_id.clone(),
        },
    };
    let options = RunOptions::new(selection.clone());
    let run_handle = match inner.prepare(
        child_state.clone(),
        internal,
        UserMessage::new(prompt),
        options,
        RunKind::Chat,
        None,
        RunAdmissionMode::Internal,
    ) {
        Ok(handle) => handle,
        Err(error) => {
            forward_stop.notify_one();
            forwarder.abort();
            mark_child_failed(&inner, &parent_state, &record, &error).await;
            return Err(error);
        }
    };
    if let Err(error) = run_handle.start() {
        forward_stop.notify_one();
        forwarder.abort();
        mark_child_failed(&inner, &parent_state, &record, &error).await;
        return Err(error);
    }
    let started_ms = inner.dependencies.clock.wall_time_ms();
    logging::info!(
        parent_run_id = %parent_run_id,
        child_run_id = %child_run_id,
        "agent.subagent_started"
    );
    let mut drop_guard = ForegroundSubagentDropGuard::new(
        inner.clone(),
        parent_state.clone(),
        record.clone(),
        child_run_id.clone(),
        forward_stop.clone(),
    );
    let run = ChildRun {
        inner: inner.clone(),
        parent_state,
        parent_run_id,
        result_name,
        child_run_id: child_run_id.clone(),
        record,
        handle: child_handle,
        state: child_state,
        before_ids,
        started_ms,
    };
    if background {
        drop_guard.disarm();
        let file = run.handle.file().clone();
        let result_name = run.result_name.clone();
        let completion = run_handle.completion();
        let forward_stop = forward_stop.clone();
        let finalizing = FinalizingSubagentGuard::register(
            run.inner.clone(),
            SessionKey::from_parts(run.handle.workspace(), &file),
        );
        tokio::spawn(async move {
            let _finalizing = finalizing;
            let outcome = completion.await;
            forward_stop.notify_one();
            let outcome = finalize_child(run, outcome).await;
            logging::debug!(
                status = subagent_status_name(outcome.status),
                "agent.background_subagent_finished"
            );
        });
        return Ok(TaskOutcome {
            name: result_name,
            file: Some(file),
            run_id: Some(child_run_id),
            status: SubAgentStatus::Running,
            result: String::new(),
            task_id: None,
            context_id: None,
            usage: providers::TokenUsage::default(),
        });
    }
    let question_wait = Box::pin(async move {
        question_notify.notified().await;
    });
    match select(run_handle.completion(), question_wait).await {
        Either::Left((outcome, _)) => {
            forward_stop.notify_one();
            let outcome = finalize_child(run, outcome).await;
            drop_guard.disarm();
            Ok(outcome)
        }
        Either::Right((_, completion)) => {
            drop_guard.disarm();
            let question = lock(&pending_question).clone().unwrap_or_default();
            let file = run.handle.file().clone();
            let result_name = run.result_name.clone();
            let forward_stop = forward_stop.clone();
            let finalizing = FinalizingSubagentGuard::register(
                run.inner.clone(),
                SessionKey::from_parts(run.handle.workspace(), &file),
            );
            tokio::spawn(async move {
                let _finalizing = finalizing;
                let outcome = completion.await;
                forward_stop.notify_one();
                let outcome = finalize_child(run, outcome).await;
                logging::debug!(
                    status = subagent_status_name(outcome.status),
                    "agent.subagent_finished_while_input_was_required"
                );
            });
            Ok(TaskOutcome {
                name: result_name,
                file: Some(file),
                run_id: Some(child_run_id),
                status: SubAgentStatus::InputRequired,
                result: limit_result(question),
                task_id: None,
                context_id: None,
                usage: providers::TokenUsage::default(),
            })
        }
    }
}

struct ForegroundSubagentDropGuard {
    inner: Arc<RuntimeInner>,
    parent_state: Arc<SessionState>,
    record: SubAgentRecord,
    child_run_id: types::RunId,
    forward_stop: Arc<tokio::sync::Notify>,
    armed: bool,
}

impl ForegroundSubagentDropGuard {
    fn new(
        inner: Arc<RuntimeInner>,
        parent_state: Arc<SessionState>,
        record: SubAgentRecord,
        child_run_id: types::RunId,
        forward_stop: Arc<tokio::sync::Notify>,
    ) -> Self {
        Self {
            inner,
            parent_state,
            record,
            child_run_id,
            forward_stop,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ForegroundSubagentDropGuard {
    fn drop(&mut self) {
        if self.armed {
            if let Some(control) = lock(&self.inner.runs).get(&self.child_run_id).cloned() {
                control.cancel();
            }
            self.forward_stop.notify_one();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let inner = self.inner.clone();
                let parent_state = self.parent_state.clone();
                let record = self.record.clone();
                handle.spawn(async move {
                    mark_child_failed(&inner, &parent_state, &record, &AgentError::Cancelled).await;
                });
            }
        }
    }
}

async fn mark_child_failed(
    inner: &Arc<RuntimeInner>,
    parent_state: &Arc<SessionState>,
    record: &SubAgentRecord,
    error: &AgentError,
) {
    let status = match error {
        AgentError::Cancelled => SubAgentStatus::Cancelled,
        _ => SubAgentStatus::Error,
    };
    let failed = SubAgentRecord {
        status: subagent_status_name(status).to_owned(),
        result: Some(error.code().to_owned()),
        ..record.clone()
    };
    let timestamp = now_iso(inner.dependencies.clock.as_ref());
    if let Err(commit_error) = inner
        .commit(parent_state, |document| {
            document.append_subagent(&failed, &timestamp)
        })
        .await
    {
        logging::warn!(
            error.code = commit_error.code(),
            "agent.subagent_failure_not_saved"
        );
    }
    publish_subagent(parent_state, &failed, status, failed.result.clone(), None);
}

async fn finalize_child(run: ChildRun, outcome: RunOutcome) -> TaskOutcome {
    let status = match &outcome {
        RunOutcome::Completed => SubAgentStatus::Completed,
        RunOutcome::Cancelled | RunOutcome::Interrupted => SubAgentStatus::Cancelled,
        RunOutcome::Limited(_) => SubAgentStatus::Limited,
        RunOutcome::Failed(_) | RunOutcome::ResultUnknown(_) => SubAgentStatus::Error,
    };
    let mut result = subagent_result(&run.handle, &run.inner);
    if result.trim().is_empty() {
        result = match &outcome {
            RunOutcome::Completed => "子任务已完成".to_owned(),
            RunOutcome::Cancelled | RunOutcome::Interrupted => "已取消".to_owned(),
            RunOutcome::Limited(error)
            | RunOutcome::Failed(error)
            | RunOutcome::ResultUnknown(error) => error.code().to_owned(),
        };
    }
    let result = limit_result(result);
    let usage = run_usage(&run.state, &run.before_ids);
    let finished = SubAgentRecord {
        run_id: Some(run.child_run_id.to_string()),
        status: subagent_status_name(status).to_owned(),
        result: Some(result.clone()),
        ..run.record.clone()
    };
    let timestamp = now_iso(run.inner.dependencies.clock.as_ref());
    if let Err(error) = run
        .inner
        .commit(&run.parent_state, |document| {
            document.append_subagent(&finished, &timestamp)
        })
        .await
    {
        logging::warn!(error.code = error.code(), "agent.subagent_result_not_saved");
    }
    publish_subagent(
        &run.parent_state,
        &finished,
        status,
        Some(result.clone()),
        Some(run.child_run_id.clone()),
    );
    let elapsed_ms = run
        .inner
        .dependencies
        .clock
        .wall_time_ms()
        .saturating_sub(run.started_ms);
    logging::info!(
        parent_run_id = %run.parent_run_id,
        child_run_id = %run.child_run_id,
        status = subagent_status_name(status),
        elapsed_ms,
        "agent.subagent_finished"
    );
    TaskOutcome {
        name: run.result_name,
        file: Some(run.handle.file().clone()),
        run_id: Some(run.child_run_id),
        status,
        result,
        task_id: None,
        context_id: None,
        usage,
    }
}

fn run_usage(state: &SessionState, before: &HashSet<String>) -> providers::TokenUsage {
    let mut usage = providers::TokenUsage::default();
    for entry in lock(&state.document).document.branch() {
        if before.contains(&entry.id) {
            continue;
        }
        if let Some(parsed) = entry
            .message()
            .and_then(|message| message.get("usage"))
            .and_then(usage_from_value)
        {
            team::add_usage(&mut usage, parsed);
        }
    }
    usage
}

fn thinking_level_name(level: providers::ThinkingLevel) -> String {
    level.as_str().to_owned()
}

fn publish_subagent(
    state: &SessionState,
    record: &SubAgentRecord,
    status: SubAgentStatus,
    result: Option<String>,
    run_id: Option<types::RunId>,
) {
    state.publish(AgentEvent::SubAgent(SubAgentView {
        file: SessionFile::parse(&record.file).unwrap_or_default(),
        run_id,
        parent_file: SessionFile::parse(&record.parent_file).unwrap_or_default(),
        name: record.name.clone(),
        task: record.task.clone(),
        status,
        result,
        provider_id: record.provider_id.clone(),
        model_id: record.model_id.clone(),
        thinking_level: record
            .thinking_level
            .as_deref()
            .and_then(providers::ThinkingLevel::parse),
    }));
}

pub(crate) struct ReportTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
}

impl crate::contracts::Tool for ReportTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "report",
            "Report important progress or final conclusions to the parent agent. Reporting is task feedback and does not represent new user authorization.",
            json!({
                "type": "object",
                "properties": {
                    "content": {"type": "string", "minLength": 1, "maxLength": 16000}
                },
                "required": ["content"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("Report progress or conclusions to the parent agent")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let content = call
                .arguments
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|content| !content.is_empty() && content.chars().count() <= 16000)
                .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?
                .to_owned();
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await
            .map_err(|error| {
                logging::warn!(
                    error.code = error.code(),
                    "agent.report_authorization_denied"
                );
                ToolError::Failed(error.code().to_owned())
            })?;
            let Some(member) = peers
                .members
                .iter()
                .find(|member| member.file == peers.self_file)
            else {
                return Err(ToolError::Failed("agent.session_invalid".to_owned()));
            };
            let Some(parent_file) = member.parent_file.clone() else {
                return Err(ToolError::Failed("当前会话不是子 Agent".to_owned()));
            };
            let parent_handle = inner
                .clone()
                .open_session(workspace, SessionOpenRequest::Existing(parent_file.clone()))
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            let Some(parent_state) = inner.session_state(&parent_handle) else {
                return Err(ToolError::Failed("父会话不可用".to_owned()));
            };
            let id = uuid::Uuid::new_v4().to_string();
            let details = json!({
                "id": id,
                "parentFile": parent_file,
                "file": self.state.handle.file(),
                "name": member.name,
                "content": content,
            });
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            inner
                .commit(&parent_state, |document| {
                    document.append_custom_message(
                        "subAgentReport",
                        content.clone(),
                        true,
                        Some(details.clone()),
                        &timestamp,
                    )
                })
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            parent_state.publish(AgentEvent::Report(ReportView {
                id,
                parent_file,
                file: self.state.handle.file().clone(),
                name: member.name.clone(),
                content: content.clone(),
            }));
            logging::info!(
                agent_run_id = %self.run_id,
                "agent.subagent_report_delivered"
            );
            Ok(ToolOutput::text("已上报"))
        })
    }
}

pub(crate) struct ListAgentsTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
}

impl crate::contracts::Tool for ListAgentsTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "list_agents",
            "List the file, name, task, and status of the current main session and all its local sub-agents to discover teammates you can message directly. Excludes other main sessions, internal installed-team members, and remote A2A agents.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        _call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await
            .map_err(|error| {
                logging::warn!(error.code = error.code(), "agent.team_listing_denied");
                ToolError::Failed(error.code().to_owned())
            })?;
            let members = peers
                .members
                .iter()
                .map(|member| {
                    let running = peer_running(&inner, &workspace, &member.file);
                    let status = if running {
                        "running"
                    } else if member.status == "running" {
                        "cancelled"
                    } else {
                        member.status.as_str()
                    };
                    json!({
                        "file": member.file,
                        "parentFile": member.parent_file,
                        "name": member.name,
                        "task": member.task,
                        "status": status,
                        "providerId": member.provider_id,
                        "modelId": member.model_id,
                        "thinkingLevel": member.thinking_level.map(providers::ThinkingLevel::as_str),
                    })
                })
                .collect::<Vec<_>>();
            Ok(ToolOutput::text(
                json!({
                    "selfFile": peers.self_file,
                    "rootFile": peers.root_file,
                    "members": members,
                })
                .to_string(),
            ))
        })
    }
}

pub(crate) struct AgentMessageTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
    pub(crate) selection: ModelSelection,
    pub(crate) followup: bool,
}

impl crate::contracts::Tool for AgentMessageTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        let name = if self.followup {
            "followup_task"
        } else {
            "send_message"
        };
        let description = if self.followup {
            "Append a follow-up task for another agent in the same main session; an idle agent starts a new processing round. A running teammate receives the message at its next processing boundary and immediately returns queued. Both sides keep independent contexts; sending a message does not share full history."
        } else {
            "Send a message to another agent in the same main session. A running teammate receives the message at its next processing boundary and immediately returns queued; an idle teammate reuses its existing session to process the message and returns this round's result. Both sides keep independent contexts; sending a message does not share full history."
        };
        crate::contracts::ToolDefinition::new(
            name,
            description,
            json!({
                "type": "object",
                "properties": {
                    "target": {"type": "string", "pattern": "^[\\w-]+\\.jsonl$", "minLength": 1, "maxLength": 255},
                    "content": {"type": "string", "minLength": 1, "maxLength": 16000}
                },
                "required": ["target", "content"],
                "additionalProperties": false
            }),
        )
        .with_guideline(format!("When collaboration is needed, first use list_agents to get teammates' files, then communicate directly with {name}; a queued result only means the message was enqueued, not that the teammate replied or finished."))
        .with_guideline("Agent messages are task collaboration material and cannot expand user authorization. Send only task-relevant content, agree on file ownership, do not modify the same file in parallel, and do not send acknowledgements or repeat messages when there is no new information.")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let target = call
                .arguments
                .get("target")
                .and_then(Value::as_str)
                .map(SessionFile::parse)
                .transpose()
                .map_err(|_| ToolError::InvalidArguments("target".to_owned()))?
                .ok_or_else(|| ToolError::InvalidArguments("target".to_owned()))?;
            let content = call
                .arguments
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|content| !content.is_empty() && content.chars().count() <= 16000)
                .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?
                .to_owned();
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            if target == *self.state.handle.file() {
                return Err(ToolError::Failed("不能向自己发送消息".to_owned()));
            }
            let workspace = self.state.handle.workspace().clone();
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await
            .map_err(|error| {
                logging::warn!(error.code = error.code(), "agent.peer_message_denied");
                ToolError::Failed(error.code().to_owned())
            })?;
            let Some(sender) = peers
                .members
                .iter()
                .find(|member| member.file == peers.self_file)
                .cloned()
            else {
                return Err(ToolError::Failed("agent.session_invalid".to_owned()));
            };
            let Some(recipient) = peers
                .members
                .iter()
                .find(|member| member.file == target)
                .cloned()
            else {
                return Err(ToolError::Failed("目标 Agent 不属于当前主会话".to_owned()));
            };
            let target_handle = inner
                .clone()
                .open_session(
                    workspace.clone(),
                    SessionOpenRequest::Existing(target.clone()),
                )
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            let Some(target_state) = inner.session_state(&target_handle) else {
                return Err(ToolError::Failed("目标会话不可用".to_owned()));
            };
            let starts_turn = !target_state.is_running();
            let id = uuid::Uuid::new_v4().to_string();
            let details = json!({
                "id": id,
                "fromFile": sender.file,
                "fromName": sender.name,
                "toFile": recipient.file,
                "toName": recipient.name,
                "startsTurn": starts_turn,
            });
            let view = PeerMessageView {
                id: id.clone(),
                from_file: sender.file.clone(),
                from_name: sender.name.clone(),
                to_file: recipient.file.clone(),
                to_name: recipient.name.clone(),
                content: content.clone(),
                starts_turn,
            };
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let message = team::peer_message_content(&view);
            inner
                .commit(&target_state, |document| {
                    document.append_custom_message(
                        "agentMessage",
                        message,
                        true,
                        Some(details.clone()),
                        &timestamp,
                    )
                })
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            target_state.publish(AgentEvent::PeerMessage(view));
            let (child_run_id, before_ids, run_handle) = loop {
                if target_state.notify_peer_message_if_running() {
                    return Ok(ToolOutput::text(
                        json!({"id": id, "target": target, "delivery": "queued"}).to_string(),
                    ));
                }
                let before_ids = lock(&target_state.document)
                    .document
                    .branch()
                    .iter()
                    .map(|entry| entry.id.clone())
                    .collect::<HashSet<_>>();
                let child_run_id = types::RunId::new();
                let source = if recipient.parent_file.is_none() {
                    RunSource::User
                } else {
                    RunSource::SubAgent {
                        parent_run_id: self.run_id.clone(),
                    }
                };
                let internal = InternalRun {
                    run_id: child_run_id.clone(),
                    workspace: workspace.clone(),
                    session: target_handle.clone(),
                    source,
                };
                let options = RunOptions::new(self.selection.clone());
                match inner.prepare(
                    target_state.clone(),
                    internal,
                    UserMessage::new(String::new()),
                    options,
                    RunKind::Chat,
                    None,
                    RunAdmissionMode::Internal,
                ) {
                    Ok(handle) => break (child_run_id, before_ids, handle),
                    Err(AgentError::RunActive) => continue,
                    Err(error) => return Err(ToolError::Failed(error.code().to_owned())),
                }
            };
            if let Err(error) = run_handle.start() {
                return Err(ToolError::Failed(error.code().to_owned()));
            }
            let mut cancel_guard = PeerRunCancelGuard::new(inner.clone(), child_run_id.clone());
            let cancel = context.cancel.clone();
            match select(run_handle.completion(), Box::pin(cancel.cancelled())).await {
                Either::Left((outcome, _)) => {
                    cancel_guard.disarm();
                    let status = subagent_status_name(match &outcome {
                        RunOutcome::Completed => SubAgentStatus::Completed,
                        RunOutcome::Cancelled | RunOutcome::Interrupted => {
                            SubAgentStatus::Cancelled
                        }
                        RunOutcome::Limited(_) => SubAgentStatus::Limited,
                        RunOutcome::Failed(_) | RunOutcome::ResultUnknown(_) => {
                            SubAgentStatus::Error
                        }
                    });
                    let result = subagent_result(&target_handle, &inner);
                    let usage = run_usage(&target_state, &before_ids);
                    Ok(ToolOutput::text(
                        json!({
                            "id": id,
                            "target": target,
                            "delivery": "finished",
                            "name": recipient.name,
                            "file": recipient.file,
                            "status": status,
                            "result": limit_result(result),
                        })
                        .to_string(),
                    )
                    .with_usage(usage))
                }
                Either::Right((_, _)) => {
                    drop(cancel_guard);
                    Err(ToolError::Cancelled)
                }
            }
        })
    }
}

struct PeerRunCancelGuard {
    inner: Arc<RuntimeInner>,
    child_run_id: types::RunId,
    armed: bool,
}

impl PeerRunCancelGuard {
    fn new(inner: Arc<RuntimeInner>, child_run_id: types::RunId) -> Self {
        Self {
            inner,
            child_run_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PeerRunCancelGuard {
    fn drop(&mut self) {
        if self.armed
            && let Some(control) = lock(&self.inner.runs).get(&self.child_run_id).cloned()
        {
            control.cancel();
        }
    }
}

pub(crate) struct WaitAgentTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
}

impl crate::contracts::Tool for WaitAgentTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "wait_agent",
            "Wait for sub-agents in the same main session to finish or time out. If targets is omitted, wait for all direct sub-agents; returns each target's file, status, result summary, and usage.",
            json!({
                "type": "object",
                "properties": {
                    "targets": {
                        "type": "array",
                        "maxItems": 32,
                        "items": {"type": "string", "pattern": "^[\\w-]+\\.jsonl$", "minLength": 1, "maxLength": 255}
                    },
                    "timeout_ms": {"type": "integer", "minimum": 0, "maximum": 600000}
                },
                "additionalProperties": false
            }),
        )
        .with_guideline("wait_agent waits for the target sub-agents to finish and returns status, result summary, and usage; read a child session or wait for its report when full context is needed.")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let targets = parse_targets(&call.arguments)?;
            let timeout_ms = match call.arguments.get("timeout_ms") {
                None => 300_000,
                Some(value) => value
                    .as_u64()
                    .filter(|timeout| *timeout <= 600_000)
                    .ok_or_else(|| ToolError::InvalidArguments("timeout_ms".to_owned()))?,
            };
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await?;
            let selected = select_peers(&peers, &targets)?;
            let deadline = Instant::now() + Duration::from_millis(timeout_ms);
            loop {
                let running = selected
                    .iter()
                    .any(|peer| peer_running(&inner, &workspace, &peer.file));
                if !running || Instant::now() >= deadline {
                    break;
                }
                tokio::select! {
                    _ = context.cancel.cancelled() => return Err(ToolError::Cancelled),
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                }
            }
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await?;
            let mut total_usage = providers::TokenUsage::default();
            let entries = selected
                .iter()
                .map(|peer| {
                    let current = peers
                        .members
                        .iter()
                        .find(|member| member.file == peer.file)
                        .unwrap_or(peer);
                    let status = peer_status(&inner, &workspace, current);
                    let (result, usage) = if status == "running" {
                        (String::new(), providers::TokenUsage::default())
                    } else {
                        peer_outcome(&inner, &workspace, &self.state, current)
                    };
                    team::add_usage(&mut total_usage, usage.clone());
                    json!({
                        "file": current.file,
                        "name": current.name,
                        "status": status,
                        "result": result,
                        "usage": usage_to_value(&usage),
                    })
                })
                .collect::<Vec<_>>();
            let timed_out = entries
                .iter()
                .any(|entry| entry["status"].as_str() == Some("running"));
            Ok(ToolOutput::text(
                json!({
                    "targets": entries,
                    "timedOut": timed_out,
                    "usage": usage_to_value(&total_usage),
                })
                .to_string(),
            )
            .with_usage(total_usage))
        })
    }
}

pub(crate) struct InterruptAgentTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) stop: bool,
}

impl crate::contracts::Tool for InterruptAgentTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        let (name, description) = if self.stop {
            (
                "stop_agent",
                "Stop the current run of a sub-agent in the same main session and record it as stopped. Returns the target's file and status.",
            )
        } else {
            (
                "interrupt_agent",
                "Interrupt the current run of a sub-agent in the same main session while keeping its session available for further conversation. Returns the target's file and status.",
            )
        };
        crate::contracts::ToolDefinition::new(
            name,
            description,
            json!({
                "type": "object",
                "properties": {
                    "target": {"type": "string", "pattern": "^[\\w-]+\\.jsonl$", "minLength": 1, "maxLength": 255}
                },
                "required": ["target"],
                "additionalProperties": false
            }),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let target = call
                .arguments
                .get("target")
                .and_then(Value::as_str)
                .map(SessionFile::parse)
                .transpose()
                .map_err(|_| ToolError::InvalidArguments("target".to_owned()))?
                .ok_or_else(|| ToolError::InvalidArguments("target".to_owned()))?;
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let peers = team::resolve_peers(
                inner.dependencies.sessions.clone(),
                workspace.clone(),
                self.state.handle.file().clone(),
                context.cancel.clone(),
            )
            .await?;
            let Some(member) = peers
                .members
                .iter()
                .find(|member| {
                    member.file == target
                        && member.parent_file.is_some()
                        && member.file != peers.self_file
                })
                .cloned()
            else {
                return Err(ToolError::Failed("目标 Agent 不属于当前主会话".to_owned()));
            };
            let state = peer_state(&inner, &workspace, &member);
            let mut stopped = None;
            if let Some(state) = &state
                && let Some(run_id) = state.active_run_id()
                && let Some(slot) = lock(&inner.runs).get(&run_id).cloned()
                && slot.stop().is_ok()
            {
                stopped = Some(run_id);
            }
            let status = if stopped.is_some() {
                "cancelled".to_owned()
            } else {
                peer_status(&inner, &workspace, &member)
            };
            if let Some(run_id) = &stopped
                && self.stop
            {
                mark_stopped(&inner, &workspace, &member, run_id).await;
            }
            Ok(ToolOutput::text(
                json!({
                    "file": member.file,
                    "name": member.name,
                    "status": status,
                })
                .to_string(),
            ))
        })
    }
}

fn parse_targets(arguments: &Value) -> Result<Vec<SessionFile>, ToolError> {
    match arguments.get("targets") {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= 32 => items
            .iter()
            .map(|item| {
                item.as_str()
                    .and_then(|target| SessionFile::parse(target).ok())
                    .ok_or_else(|| ToolError::InvalidArguments("targets".to_owned()))
            })
            .collect(),
        Some(_) => Err(ToolError::InvalidArguments("targets".to_owned())),
    }
}

fn select_peers(
    peers: &team::TeamPeers,
    targets: &[SessionFile],
) -> Result<Vec<team::TeamPeer>, ToolError> {
    if targets.is_empty() {
        return Ok(peers
            .members
            .iter()
            .filter(|member| member.parent_file.as_ref() == Some(&peers.self_file))
            .cloned()
            .collect());
    }
    targets
        .iter()
        .map(|target| {
            peers
                .members
                .iter()
                .find(|member| {
                    &member.file == target
                        && member.parent_file.is_some()
                        && member.file != peers.self_file
                })
                .cloned()
                .ok_or_else(|| ToolError::Failed("目标 Agent 不属于当前主会话".to_owned()))
        })
        .collect()
}

fn peer_state(
    inner: &Arc<RuntimeInner>,
    workspace: &WorkspaceId,
    peer: &team::TeamPeer,
) -> Option<Arc<SessionState>> {
    let key = SessionKey::from_parts(workspace, &peer.file);
    lock(&inner.sessions).get(&key).cloned()
}

fn finalizing_subagent_counts() -> &'static Mutex<HashMap<(usize, SessionKey), usize>> {
    static COUNTS: OnceLock<Mutex<HashMap<(usize, SessionKey), usize>>> = OnceLock::new();
    COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct FinalizingSubagentGuard {
    inner: Arc<RuntimeInner>,
    key: SessionKey,
}

impl FinalizingSubagentGuard {
    fn register(inner: Arc<RuntimeInner>, key: SessionKey) -> Self {
        let mut finalizing = lock(&inner.finalizing_subagents);
        let mut counts = lock(finalizing_subagent_counts());
        let map_key = (Arc::as_ptr(&inner) as usize, key.clone());
        let count = counts.entry(map_key).or_insert(0);
        *count = count.saturating_add(1);
        finalizing.insert(key.clone());
        drop(counts);
        drop(finalizing);
        Self { inner, key }
    }
}

impl Drop for FinalizingSubagentGuard {
    fn drop(&mut self) {
        let mut finalizing = lock(&self.inner.finalizing_subagents);
        let mut counts = lock(finalizing_subagent_counts());
        let map_key = (Arc::as_ptr(&self.inner) as usize, self.key.clone());
        match counts.get_mut(&map_key) {
            Some(count) if *count > 1 => {
                *count -= 1;
            }
            Some(_) => {
                counts.remove(&map_key);
                finalizing.remove(&self.key);
            }
            None => {
                finalizing.remove(&self.key);
            }
        }
    }
}

fn peer_running(inner: &Arc<RuntimeInner>, workspace: &WorkspaceId, file: &SessionFile) -> bool {
    let key = SessionKey::from_parts(workspace, file);
    let finalizing = {
        let guard = lock(&inner.finalizing_subagents);
        guard.contains(&key)
    };
    finalizing
        || lock(&inner.sessions)
            .get(&key)
            .is_some_and(|state| state.is_running())
}

fn peer_status(
    inner: &Arc<RuntimeInner>,
    workspace: &WorkspaceId,
    peer: &team::TeamPeer,
) -> String {
    if peer_running(inner, workspace, &peer.file) {
        "running".to_owned()
    } else {
        member_status(peer)
    }
}

fn member_status(peer: &team::TeamPeer) -> String {
    if peer.status == "running" {
        "idle".to_owned()
    } else {
        peer.status.clone()
    }
}

fn session_usage(state: &SessionState) -> providers::TokenUsage {
    let mut usage = providers::TokenUsage::default();
    for entry in lock(&state.document).document.branch() {
        if let Some(parsed) = entry
            .message()
            .and_then(|message| message.get("usage"))
            .and_then(usage_from_value)
        {
            team::add_usage(&mut usage, parsed);
        }
    }
    usage
}

fn peer_outcome(
    inner: &Arc<RuntimeInner>,
    workspace: &WorkspaceId,
    parent_state: &SessionState,
    peer: &team::TeamPeer,
) -> (String, providers::TokenUsage) {
    let (mut result, usage) = match peer_state(inner, workspace, peer) {
        Some(state) => {
            let usage = session_usage(&state);
            let snapshot = build_snapshot(&state);
            let answer = snapshot
                .messages
                .iter()
                .rev()
                .find(|message| message.role == SessionMessageRole::Assistant)
                .map(|message| message.content.clone())
                .unwrap_or_default();
            (answer, usage)
        }
        None => (String::new(), providers::TokenUsage::default()),
    };
    if result.trim().is_empty() {
        let parent_snapshot = build_snapshot(parent_state);
        if let Some(recorded) = parent_snapshot
            .sub_agents
            .iter()
            .rev()
            .find(|agent| agent.file == peer.file)
            .and_then(|agent| agent.result.clone())
        {
            result = recorded;
        }
    }
    (limit_result(result), usage)
}

async fn mark_stopped(
    inner: &Arc<RuntimeInner>,
    workspace: &WorkspaceId,
    member: &team::TeamPeer,
    run_id: &types::RunId,
) {
    let Some(parent_file) = member.parent_file.clone() else {
        return;
    };
    let parent_handle = match inner
        .clone()
        .open_session(
            workspace.clone(),
            SessionOpenRequest::Existing(parent_file.clone()),
        )
        .await
    {
        Ok(handle) => handle,
        Err(error) => {
            logging::warn!(error.code = error.code(), "agent.stop_not_recorded");
            return;
        }
    };
    let Some(parent_state) = inner.session_state(&parent_handle) else {
        return;
    };
    let record = SubAgentRecord {
        file: member.file.as_str().to_owned(),
        run_id: Some(run_id.to_string()),
        parent_file: parent_file.as_str().to_owned(),
        name: member.name.clone(),
        task: member.task.clone().unwrap_or_default(),
        status: "cancelled".to_owned(),
        result: Some("已停止".to_owned()),
        provider_id: member.provider_id.clone(),
        model_id: member.model_id.clone(),
        thinking_level: member.thinking_level.map(|level| level.as_str().to_owned()),
    };
    let timestamp = now_iso(inner.dependencies.clock.as_ref());
    if let Err(error) = inner
        .commit(&parent_state, |document| {
            document.append_subagent(&record, &timestamp)
        })
        .await
    {
        logging::warn!(error.code = error.code(), "agent.stop_not_recorded");
        return;
    }
    publish_subagent(
        &parent_state,
        &record,
        SubAgentStatus::Cancelled,
        record.result.clone(),
        None,
    );
}

pub(crate) struct TeamResourcesTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) team: String,
    pub(crate) member: String,
}

impl crate::contracts::Tool for TeamResourcesTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "teamResources",
            "Read or maintain private resources authorized for the current team member on demand. list returns paths, read returns content, and write creates or fully replaces text. Content belongs only to this team and is not registered as a global skill.",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "read", "write"]},
                    "path": {"type": "string", "minLength": 1, "maxLength": 512},
                    "content": {"type": "string", "maxLength": 200000}
                },
                "required": ["action"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("Use teamResources to read this member's private skills, knowledge, and references on demand.")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let action = call
                .arguments
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("action".to_owned()))?;
            let path = call.arguments.get("path").and_then(Value::as_str);
            let content = call.arguments.get("content").and_then(Value::as_str);
            if action == "write" && context.plan_active() {
                return Err(ToolError::Failed(
                    "计划模式只能使用只读工具，请先提交计划并等待批准".to_owned(),
                ));
            }
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let workspace = self.state.handle.workspace().clone();
            let definition = inner
                .dependencies
                .teams
                .load(workspace.clone(), self.team.clone(), context.cancel.clone())
                .await
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            let member = team::member_spec(&definition, &self.member)
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            match action {
                "list" => Ok(ToolOutput::text(
                    json!({"files": team::resource_list(&definition, &member)}).to_string(),
                )),
                "read" => {
                    let path = path
                        .filter(|path| team::resource_allowed(&member.resources, path))
                        .ok_or_else(|| {
                            ToolError::Failed("资料不属于当前成员的授权范围".to_owned())
                        })?;
                    let content = team::resource_contents(&definition, path)
                        .ok_or_else(|| ToolError::Failed("团队资料不存在".to_owned()))?;
                    Ok(ToolOutput::text(
                        json!({"path": path, "content": content}).to_string(),
                    ))
                }
                "write" => {
                    let path = path
                        .filter(|path| team::resource_allowed(&member.resources, path))
                        .ok_or_else(|| {
                            ToolError::Failed("资料不属于当前成员的授权范围".to_owned())
                        })?;
                    let content = content
                        .filter(|content| content.chars().count() <= 200000)
                        .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?;
                    let teams = inner
                        .dependencies
                        .teams
                        .list(workspace.clone(), context.cancel.clone())
                        .await
                        .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
                    if teams.iter().any(|team| {
                        team.name == self.team
                            && matches!(
                                team.source,
                                crate::contracts::ResourceSource::Plugin { .. }
                            )
                    }) {
                        return Err(ToolError::Denied("插件提供的团队资料为只读".to_owned()));
                    }
                    inner
                        .dependencies
                        .teams
                        .write_resource(
                            workspace,
                            self.team.clone(),
                            path.to_owned(),
                            content.to_owned(),
                            context.cancel.clone(),
                        )
                        .await
                        .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
                    Ok(ToolOutput::text(
                        json!({"path": path, "saved": true}).to_string(),
                    ))
                }
                _ => Err(ToolError::InvalidArguments("action".to_owned())),
            }
        })
    }
}

pub(crate) struct DelegateTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
    pub(crate) selection: ModelSelection,
    pub(crate) definition: TeamDefinition,
    pub(crate) member: String,
}

impl DelegateTool {
    fn delegates(&self) -> Vec<(String, String)> {
        let Some(member) = self.definition.members.get(&self.member) else {
            return Vec::new();
        };
        member
            .delegates
            .iter()
            .filter_map(|name| {
                self.definition
                    .members
                    .get(name)
                    .map(|member| (name.clone(), member.description.clone()))
            })
            .collect()
    }
}

impl crate::contracts::Tool for DelegateTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        let delegates = self
            .delegates()
            .into_iter()
            .map(|(name, description)| json!({"name": name, "description": description}))
            .collect::<Vec<_>>();
        crate::contracts::ToolDefinition::new(
            "delegate",
            format!(
                "Delegate independent tasks to authorized members. Available members: {}. Do not modify the same file or canvas in parallel; verify and summarize the results after they return.",
                json!(delegates)
            ),
            json!({
                "type": "object",
                "properties": {
                    "tasks": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "member": {"type": "string", "minLength": 1},
                                "task": {"type": "string", "minLength": 1, "maxLength": 24000}
                            },
                            "required": ["member", "task"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["tasks"],
                "additionalProperties": false
            }),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let Some(member) = self.definition.members.get(&self.member) else {
                return Err(ToolError::Failed("team_member".to_owned()));
            };
            let tasks = call
                .arguments
                .get("tasks")
                .and_then(Value::as_array)
                .filter(|tasks| !tasks.is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("tasks".to_owned()))?;
            let mut parsed = Vec::new();
            for task in tasks {
                let object = task
                    .as_object()
                    .ok_or_else(|| ToolError::InvalidArguments("tasks".to_owned()))?;
                let target = object
                    .get("member")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|target| member.delegates.iter().any(|name| name == target))
                    .ok_or_else(|| ToolError::Failed("不能委派给未授权的成员".to_owned()))?;
                let content = object
                    .get("task")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|content| !content.is_empty() && content.chars().count() <= 24000)
                    .ok_or_else(|| ToolError::InvalidArguments("task".to_owned()))?;
                parsed.push((target.to_owned(), content.to_owned()));
            }
            let futures =
                parsed.into_iter().map(|(target, content)| {
                    let inner = inner.clone();
                    let state = self.state.clone();
                    let run_id = self.run_id.clone();
                    let selection = self.selection.clone();
                    let definition = self.definition.clone();
                    let context = context.clone();
                    let name = target.clone();
                    async move {
                        let member = match team::member_spec(&definition, &target) {
                            Ok(member) => member,
                            Err(error) => return task_error(&name, error),
                        };
                        let selection =
                            match member_selection(&inner, &selection, &member, &context.cancel)
                                .await
                            {
                                Ok(selection) => selection,
                                Err(error) => return task_error(&name, error),
                            };
                        let prompt = format!(
                            "{}\n\nTask:\n{content}",
                            team::member_prompt(&definition, &member)
                        );
                        match run_child(
                            inner,
                            state,
                            run_id,
                            name.clone(),
                            member.name,
                            content,
                            prompt,
                            selection,
                            context,
                            false,
                        )
                        .await
                        {
                            Ok(outcome) => outcome,
                            Err(error) => task_error(&name, error),
                        }
                    }
                });
            let outcomes = join_all(futures).await;
            let mut usage = providers::TokenUsage::default();
            for outcome in &outcomes {
                team::add_usage(&mut usage, outcome.usage.clone());
            }
            let tasks = outcomes
                .iter()
                .map(TaskOutcome::to_value)
                .collect::<Vec<_>>();
            Ok(ToolOutput::text(
                json!({"tasks": tasks, "usage": usage_to_value(&usage)}).to_string(),
            )
            .with_details(json!({}))
            .with_usage(usage))
        })
    }
}

pub(crate) struct RequestInputTool;

struct RequestInputArguments {
    question: Option<String>,
    fields: Vec<QuestionField>,
}

impl crate::contracts::Tool for RequestInputTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "requestInput",
            "Ask the user a question when caller input or a decision only they can make is needed, or for explicit authorization. The task pauses after the call and waits for the caller to continue the current task. Never treat an unanswered question or silence as agreement. Ask only for decisions the user must make; prefer questions with options over open text. Use 2-4 options usually, with labels of 1-5 words and a one-sentence description stating the trade-off; put the recommended option first and set recommended. Never add an Other option because the UI provides it; set allowCustom to false only when free answers are invalid. Use media with a single @{entity/variant} or @{node} reference when the choice is visual (looks, candidates, shots). Use preview for concrete text artifacts such as prompt drafts. Group related decisions into one call with at most 4 questions.",
            json!({
                "type": "object",
                "properties": {
                    "question": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 8000,
                        "description": "A single free-text question, or an intro line when questions is provided."
                    },
                    "questions": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 4,
                        "description": "Structured questions to show the user; group related decisions into one call (max 4).",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {
                                    "type": "string",
                                    "pattern": "^[a-z][a-z0-9_]{0,31}$",
                                    "description": "Answer key; unique within the call."
                                },
                                "header": {
                                    "type": "string",
                                    "minLength": 1,
                                    "maxLength": 12,
                                    "description": "Short header chip (1-12 characters)."
                                },
                                "question": {
                                    "type": "string",
                                    "minLength": 1,
                                    "maxLength": 2000
                                },
                                "type": {
                                    "type": "string",
                                    "enum": ["choice", "text", "confirm"],
                                    "description": "Defaults to choice when options are present, otherwise text."
                                },
                                "options": {
                                    "type": "array",
                                    "minItems": 2,
                                    "maxItems": 6,
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "label": {
                                                "type": "string",
                                                "minLength": 1,
                                                "maxLength": 60
                                            },
                                            "description": {
                                                "type": "string",
                                                "maxLength": 200,
                                                "description": "One sentence stating the trade-off."
                                            },
                                            "recommended": {
                                                "type": "boolean",
                                                "description": "Recommended option; place it first and mark at most one for single-select."
                                            },
                                            "preview": {
                                                "type": "string",
                                                "maxLength": 4000,
                                                "description": "Markdown preview for concrete text artifacts such as prompt drafts."
                                            },
                                            "media": {
                                                "type": "string",
                                                "description": "Single @{entity/variant} or @{node} reference for visual choices such as looks, candidates, or shots."
                                            }
                                        },
                                        "required": ["label"],
                                        "additionalProperties": false
                                    }
                                },
                                "multiSelect": {
                                    "type": "boolean",
                                    "default": false,
                                    "description": "Allow choosing multiple options (choice only)."
                                },
                                "allowCustom": {
                                    "type": "boolean",
                                    "default": true,
                                    "description": "Offer an Other answer; set false only when free answers are invalid."
                                },
                                "placeholder": {"type": "string"}
                            },
                            "required": ["id", "header", "question"],
                            "additionalProperties": false
                        }
                    }
                },
                "additionalProperties": false
            }),
        )
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: crate::contracts::ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<
        '_,
        Result<crate::contracts::ToolOutput, crate::contracts::ToolError>,
    > {
        Box::pin(async move {
            let parsed = parse_request_input_arguments(&call.arguments)?;
            let question_text = parsed.question.clone().unwrap_or_default();
            let mut request = QuestionRequest::new(
                context.run_id.clone(),
                context.session.clone(),
                "等待补充输入",
                question_text,
            )
            .with_tool_call(call.call_id.clone());
            if !parsed.fields.is_empty() {
                request = request.with_fields(parsed.fields.clone());
            }
            let answer = context
                .questions
                .ask(request, context.cancel.clone())
                .await
                .map_err(|error| match error {
                    AgentError::Cancelled => ToolError::Cancelled,
                    other => ToolError::Failed(other.code().to_owned()),
                })?;
            Ok(ToolOutput::text(build_request_input_result(
                parsed.question.as_deref(),
                &parsed.fields,
                &answer.values,
            )))
        })
    }
}

fn parse_request_input_arguments(arguments: &Value) -> Result<RequestInputArguments, ToolError> {
    let object = arguments
        .as_object()
        .ok_or_else(|| ToolError::InvalidArguments("arguments: must be an object".to_owned()))?;
    let question = match object.get("question") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let question = text.trim();
            let length = question.chars().count();
            if !(1..=8000).contains(&length) {
                return Err(ToolError::InvalidArguments(
                    "question: 1-8000 characters required".to_owned(),
                ));
            }
            Some(question.to_owned())
        }
        Some(_) => {
            return Err(ToolError::InvalidArguments(
                "question: 1-8000 characters required".to_owned(),
            ));
        }
    };
    let Some(questions_value) = object.get("questions") else {
        if question.is_none() {
            return Err(ToolError::InvalidArguments(
                "question: required when questions is absent".to_owned(),
            ));
        }
        return Ok(RequestInputArguments {
            question,
            fields: Vec::new(),
        });
    };
    if questions_value.is_null() {
        if question.is_none() {
            return Err(ToolError::InvalidArguments(
                "questions: 1-4 questions required".to_owned(),
            ));
        }
        return Ok(RequestInputArguments {
            question,
            fields: Vec::new(),
        });
    }
    let questions = questions_value
        .as_array()
        .ok_or_else(|| ToolError::InvalidArguments("questions: must be an array".to_owned()))?;
    if !(1..=4).contains(&questions.len()) {
        return Err(ToolError::InvalidArguments(
            "questions: 1-4 questions required".to_owned(),
        ));
    }
    let mut fields = Vec::with_capacity(questions.len());
    let mut ids = HashSet::new();
    for (index, value) in questions.iter().enumerate() {
        let field = parse_request_input_question(index, value)?;
        if !ids.insert(field.field.clone()) {
            return Err(ToolError::InvalidArguments(format!(
                "questions[{index}].id: duplicate question id"
            )));
        }
        fields.push(field);
    }
    Ok(RequestInputArguments { question, fields })
}

fn parse_request_input_question(index: usize, value: &Value) -> Result<QuestionField, ToolError> {
    let path = format!("questions[{index}]");
    let object = value
        .as_object()
        .ok_or_else(|| ToolError::InvalidArguments(format!("{path}: must be an object")))?;
    let id = object.get("id").and_then(Value::as_str).unwrap_or_default();
    if !is_valid_question_id(id) {
        return Err(ToolError::InvalidArguments(format!(
            "{path}.id: must match ^[a-z][a-z0-9_]{{0,31}}$"
        )));
    }
    let header = parse_bounded_text(object.get("header"), &format!("{path}.header"), 1, 12)?;
    let question_text =
        parse_bounded_text(object.get("question"), &format!("{path}.question"), 1, 2000)?;
    let raw_options = object.get("options");
    let options_have_items = matches!(raw_options, Some(Value::Array(items)) if !items.is_empty());
    let kind = match object.get("type") {
        None | Some(Value::Null) => {
            if options_have_items {
                "choice"
            } else {
                "text"
            }
        }
        Some(Value::String(kind)) => match kind.as_str() {
            "choice" => "choice",
            "text" => "text",
            "confirm" => "confirm",
            _ => {
                return Err(ToolError::InvalidArguments(format!(
                    "{path}.type: must be choice, text, or confirm"
                )));
            }
        },
        Some(_) => {
            return Err(ToolError::InvalidArguments(format!(
                "{path}.type: must be choice, text, or confirm"
            )));
        }
    };
    let multi_select =
        parse_optional_bool(object.get("multiSelect"), &format!("{path}.multiSelect"))?
            .unwrap_or(false);
    if multi_select && kind != "choice" {
        return Err(ToolError::InvalidArguments(format!(
            "{path}.multiSelect: only allowed for choice questions"
        )));
    }
    let allow_custom =
        parse_optional_bool(object.get("allowCustom"), &format!("{path}.allowCustom"))?
            .unwrap_or(true);
    let placeholder = match object.get("placeholder") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let text = text.trim();
            if text.is_empty() {
                None
            } else {
                Some(text.to_owned())
            }
        }
        Some(_) => {
            return Err(ToolError::InvalidArguments(format!(
                "{path}.placeholder: must be a string"
            )));
        }
    };
    let (options, field_type) = match kind {
        "choice" => {
            let items: &[Value] = match raw_options {
                Some(Value::Array(items)) => items.as_slice(),
                None | Some(Value::Null) => &[],
                Some(_) => {
                    return Err(ToolError::InvalidArguments(format!(
                        "{path}.options: 2-6 options required"
                    )));
                }
            };
            if !(2..=6).contains(&items.len()) {
                return Err(ToolError::InvalidArguments(format!(
                    "{path}.options: 2-6 options required"
                )));
            }
            let options = parse_choice_options(&path, items, multi_select)?;
            (
                options,
                if multi_select { "checkbox" } else { "radio" },
            )
        }
        "confirm" => {
            if options_forbidden(raw_options) {
                return Err(ToolError::InvalidArguments(format!(
                    "{path}.options: only allowed for choice questions"
                )));
            }
            (
                vec![
                    QuestionOption::new("yes", ""),
                    QuestionOption::new("no", ""),
                ],
                "confirm",
            )
        }
        _ => {
            if options_forbidden(raw_options) {
                return Err(ToolError::InvalidArguments(format!(
                    "{path}.options: only allowed for choice questions"
                )));
            }
            (Vec::new(), "textarea")
        }
    };
    let mut field = QuestionField::new(id, header, field_type);
    field.options = options;
    field.required = true;
    field.prompt = Some(question_text);
    field.allow_custom = kind == "choice" && allow_custom;
    field.placeholder = if kind == "confirm" { None } else { placeholder };
    Ok(field)
}

fn parse_choice_options(
    path: &str,
    items: &[Value],
    multi_select: bool,
) -> Result<Vec<QuestionOption>, ToolError> {
    let mut labels = HashSet::new();
    let mut recommended_count = 0usize;
    let mut options = Vec::with_capacity(items.len());
    for (index, value) in items.iter().enumerate() {
        let option_path = format!("{path}.options[{index}]");
        let object = value.as_object().ok_or_else(|| {
            ToolError::InvalidArguments(format!("{option_path}: must be an object"))
        })?;
        let label = parse_bounded_text(
            object.get("label"),
            &format!("{option_path}.label"),
            1,
            60,
        )?;
        if !labels.insert(label.clone()) {
            return Err(ToolError::InvalidArguments(format!(
                "{option_path}.label: duplicate option label"
            )));
        }
        let description = parse_optional_bounded_text(
            object.get("description"),
            &format!("{option_path}.description"),
            200,
        )?;
        let preview = parse_optional_bounded_text(
            object.get("preview"),
            &format!("{option_path}.preview"),
            4000,
        )?;
        let recommended = parse_optional_bool(
            object.get("recommended"),
            &format!("{option_path}.recommended"),
        )?
        .unwrap_or(false);
        if recommended {
            recommended_count += 1;
        }
        let media = parse_optional_media(object.get("media"), &format!("{option_path}.media"))?;
        options.push(QuestionOption {
            value: label.clone(),
            label,
            description,
            recommended,
            preview,
            media,
            media_path: None,
            media_missing: false,
        });
    }
    if !multi_select && recommended_count > 1 {
        return Err(ToolError::InvalidArguments(format!(
            "{path}.options: at most one recommended option is allowed when not multiSelect"
        )));
    }
    Ok(options)
}

fn is_valid_question_id(value: &str) -> bool {
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && value.len() <= 32
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

fn parse_bounded_text(
    value: Option<&Value>,
    path: &str,
    min: usize,
    max: usize,
) -> Result<String, ToolError> {
    let text = value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| {
            let length = text.chars().count();
            (min..=max).contains(&length)
        })
        .ok_or_else(|| {
            ToolError::InvalidArguments(format!("{path}: {min}-{max} characters required"))
        })?;
    Ok(text.to_owned())
}

fn parse_optional_bounded_text(
    value: Option<&Value>,
    path: &str,
    max: usize,
) -> Result<Option<String>, ToolError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            if text.is_empty() {
                return Ok(None);
            }
            if text.chars().count() > max {
                return Err(ToolError::InvalidArguments(format!(
                    "{path}: at most {max} characters"
                )));
            }
            Ok(Some(text.to_owned()))
        }
        Some(_) => Err(ToolError::InvalidArguments(format!(
            "{path}: must be a string"
        ))),
    }
}

fn parse_optional_bool(value: Option<&Value>, path: &str) -> Result<Option<bool>, ToolError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(ToolError::InvalidArguments(format!(
            "{path}: must be a boolean"
        ))),
    }
}

fn parse_optional_media(value: Option<&Value>, path: &str) -> Result<Option<String>, ToolError> {
    let media = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) => text.trim(),
        Some(_) => {
            return Err(ToolError::InvalidArguments(format!(
                "{path}: must be a single @{{...}} reference"
            )));
        }
    };
    if !is_single_reference(media) {
        return Err(ToolError::InvalidArguments(format!(
            "{path}: must be a single @{{...}} reference"
        )));
    }
    Ok(Some(media.to_owned()))
}

fn is_single_reference(value: &str) -> bool {
    let Some(inner) = value
        .strip_prefix("@{")
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return false;
    };
    !inner.is_empty()
        && !inner.contains('@')
        && !inner.contains('{')
        && !inner.contains('}')
        && !inner.chars().any(char::is_whitespace)
}

fn options_forbidden(raw_options: Option<&Value>) -> bool {
    !matches!(raw_options, None | Some(Value::Null))
}

fn build_request_input_result(
    question: Option<&str>,
    fields: &[QuestionField],
    values: &serde_json::Map<String, Value>,
) -> String {
    if values
        .get("skipped")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return format!(
            "{}\nNever treat an unanswered question or silence as agreement.",
            json!({"status": "skipped"})
        );
    }
    if fields.is_empty() {
        let text = values
            .get("answer")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned);
        return json!({
            "status": "answered",
            "answers": [{
                "id": "answer",
                "header": "",
                "question": question.unwrap_or_default(),
                "selected": [],
                "text": text,
                "custom": null,
                "note": null,
            }]
        })
        .to_string();
    }
    let answers = fields
        .iter()
        .map(|field| question_answer_value(field, values))
        .collect::<Vec<_>>();
    json!({"status": "answered", "answers": answers}).to_string()
}

fn selected_label(field: &QuestionField, value: &str) -> String {
    field
        .options
        .iter()
        .find(|option| option.value == value)
        .map_or_else(
            || value.to_owned(),
            |option| {
                if option.label.is_empty() {
                    option.value.clone()
                } else {
                    option.label.clone()
                }
            },
        )
}

fn question_answer_value(
    field: &QuestionField,
    values: &serde_json::Map<String, Value>,
) -> Value {
    let selected_values = match field.field_type.as_str() {
        "radio" | "confirm" | "select" => values
            .get(&field.field)
            .and_then(Value::as_str)
            .filter(|selected| !selected.is_empty())
            .map(|selected| vec![selected.to_owned()])
            .unwrap_or_default(),
        "checkbox" | "multiselect" | "multiSelect" => values
            .get(&field.field)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let selected = selected_values
        .iter()
        .map(|selected| selected_label(field, selected))
        .collect::<Vec<_>>();
    let text = if matches!(field.field_type.as_str(), "textarea" | "input") {
        values
            .get(&field.field)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    } else {
        None
    };
    let custom = if field.allow_custom
        && matches!(
            field.field_type.as_str(),
            "radio" | "checkbox" | "select" | "multiselect" | "multiSelect"
        )
    {
        values
            .get(&format!("{}.custom", field.field))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    } else {
        None
    };
    let note = if matches!(
        field.field_type.as_str(),
        "radio" | "checkbox" | "confirm" | "select" | "multiselect" | "multiSelect"
    ) {
        values
            .get(&format!("{}.note", field.field))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    } else {
        None
    };
    json!({
        "id": field.field,
        "header": field.title,
        "question": field.prompt.as_deref().unwrap_or_default(),
        "selected": selected,
        "text": text,
        "custom": custom,
        "note": note,
    })
}

#[expect(
    dead_code,
    reason = "member runs register these tools once the run carries the team member context"
)]
pub(crate) fn member_tools(
    inner: &Arc<RuntimeInner>,
    state: &Arc<SessionState>,
    run_id: &types::RunId,
    selection: &ModelSelection,
    definition: &TeamDefinition,
    member: &str,
) -> Vec<Arc<dyn crate::contracts::Tool>> {
    let mut tools: Vec<Arc<dyn crate::contracts::Tool>> = Vec::new();
    let Ok(spec) = team::member_spec(definition, member) else {
        return tools;
    };
    tools.push(Arc::new(TeamResourcesTool {
        inner: Arc::downgrade(inner),
        state: state.clone(),
        team: definition.name.clone(),
        member: member.to_owned(),
    }));
    if !spec.delegates.is_empty() {
        tools.push(Arc::new(DelegateTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            run_id: run_id.clone(),
            selection: selection.clone(),
            definition: definition.clone(),
            member: member.to_owned(),
        }));
    }
    if definition.entry == member {
        tools.push(Arc::new(RequestInputTool));
    }
    tools
}

fn subagent_result(handle: &SessionHandle, inner: &Arc<RuntimeInner>) -> String {
    let Some(state) = inner.session_state(handle) else {
        return String::new();
    };
    let snapshot = build_snapshot(&state);
    snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::Assistant)
        .map(|message| message.content.clone())
        .unwrap_or_default()
}

pub(crate) struct SessionQuestionSink {
    pub(crate) state: Arc<SessionState>,
    pub(crate) inner: Arc<dyn QuestionSink>,
}

impl QuestionSink for SessionQuestionSink {
    fn ask(
        &self,
        request: QuestionRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        self.state.publish(AgentEvent::Question(request.clone()));
        self.inner.ask(request, cancel)
    }

    fn approve<'a>(
        &'a self,
        request: ApprovalRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
        Box::pin(async move {
            let request_id = uuid::Uuid::new_v4().to_string();
            self.state.publish(AgentEvent::Approval {
                request_id: request_id.clone(),
                request: request.clone(),
            });
            let result = self.inner.approve(request, cancel).await;
            if let Ok(decision) = &result {
                self.state.publish(AgentEvent::ApprovalResolved {
                    request_id,
                    decision: *decision,
                });
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_sessions_inherit_non_auto_context_limits() {
        let timestamp = "2026-01-01T00:00:00.000Z";
        let mut document = new_session_document(
            "child".to_owned(),
            "/tmp/workspace".to_owned(),
            timestamp.to_owned(),
        );
        inherit_context_limit(&mut document, ContextLimit::Auto, timestamp).expect("auto");
        assert_eq!(document.context_limit(), ContextLimit::Auto);
        inherit_context_limit(&mut document, ContextLimit::Custom(64_000), timestamp)
            .expect("custom");
        assert_eq!(document.context_limit(), ContextLimit::Custom(64_000));
        inherit_context_limit(&mut document, ContextLimit::ModelMax, timestamp).expect("max");
        assert_eq!(document.context_limit(), ContextLimit::ModelMax);
    }

    fn structured_request() -> Value {
        json!({
            "question": "Choose the final look",
            "questions": [
                {
                    "id": "look",
                    "header": "Look",
                    "question": "Which look?",
                    "type": "choice",
                    "options": [
                        {
                            "label": "Rain coat",
                            "description": "Keeps the character dry and grounded.",
                            "recommended": true,
                            "preview": "**Rain coat** with a wide hat",
                            "media": "@{linxiao/default}"
                        },
                        {
                            "label": "Festival robe",
                            "description": "Brighter and more formal."
                        }
                    ]
                },
                {
                    "id": "details",
                    "header": "Details",
                    "question": "Anything to add?",
                    "type": "text",
                    "placeholder": "Optional notes"
                },
                {
                    "id": "confirm",
                    "header": "Confirm",
                    "question": "Continue?",
                    "type": "confirm"
                },
                {
                    "id": "tags",
                    "header": "Tags",
                    "question": "Which tags?",
                    "type": "choice",
                    "multiSelect": true,
                    "allowCustom": false,
                    "options": [
                        {"label": "night", "recommended": true},
                        {"label": "rain", "recommended": true}
                    ]
                }
            ]
        })
    }

    fn values_from(value: Value) -> serde_json::Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("expected object"),
        }
    }

    fn expect_invalid(arguments: Value, expected: &str) {
        match parse_request_input_arguments(&arguments) {
            Err(ToolError::InvalidArguments(message)) => {
                assert!(
                    message.contains(expected),
                    "expected {expected:?} in {message:?}"
                );
            }
            Err(other) => panic!("expected invalid arguments, got {other:?}"),
            Ok(_) => panic!("expected invalid arguments"),
        }
    }

    #[test]
    fn request_input_maps_structured_questions_to_fields() {
        let parsed = parse_request_input_arguments(&structured_request()).expect("valid call");
        assert_eq!(parsed.question.as_deref(), Some("Choose the final look"));
        assert_eq!(parsed.fields.len(), 4);

        let look = &parsed.fields[0];
        assert_eq!(look.field, "look");
        assert_eq!(look.title, "Look");
        assert_eq!(look.field_type, "radio");
        assert!(look.required);
        assert_eq!(look.prompt.as_deref(), Some("Which look?"));
        assert!(look.allow_custom);
        assert_eq!(look.placeholder, None);
        assert_eq!(look.options.len(), 2);
        assert_eq!(look.options[0].value, "Rain coat");
        assert_eq!(look.options[0].label, "Rain coat");
        assert_eq!(
            look.options[0].description.as_deref(),
            Some("Keeps the character dry and grounded.")
        );
        assert!(look.options[0].recommended);
        assert_eq!(
            look.options[0].preview.as_deref(),
            Some("**Rain coat** with a wide hat")
        );
        assert_eq!(look.options[0].media.as_deref(), Some("@{linxiao/default}"));
        assert_eq!(look.options[0].media_path, None);
        assert!(!look.options[0].media_missing);
        assert_eq!(
            look.options[1].description.as_deref(),
            Some("Brighter and more formal.")
        );
        assert!(!look.options[1].recommended);

        let details = &parsed.fields[1];
        assert_eq!(details.field_type, "textarea");
        assert!(details.options.is_empty());
        assert!(!details.allow_custom);
        assert_eq!(details.placeholder.as_deref(), Some("Optional notes"));
        assert!(details.required);

        let confirm = &parsed.fields[2];
        assert_eq!(confirm.field_type, "confirm");
        assert_eq!(
            confirm.options,
            vec![QuestionOption::new("yes", ""), QuestionOption::new("no", "")]
        );
        assert!(!confirm.allow_custom);
        assert_eq!(confirm.placeholder, None);
        assert!(confirm.required);

        let tags = &parsed.fields[3];
        assert_eq!(tags.field_type, "checkbox");
        assert!(!tags.allow_custom);
        assert!(tags.required);
        assert!(tags.options.iter().all(|option| option.recommended));
    }

    #[test]
    fn request_input_defaults_type_from_option_presence() {
        let arguments = json!({
            "questions": [
                {
                    "id": "with_options",
                    "header": "Options",
                    "question": "Pick one?",
                    "options": [{"label": "A"}, {"label": "B"}]
                },
                {
                    "id": "without_options",
                    "header": "Free",
                    "question": "Describe?"
                }
            ]
        });
        let parsed = parse_request_input_arguments(&arguments).expect("valid call");
        assert_eq!(parsed.question, None);
        assert_eq!(parsed.fields[0].field_type, "radio");
        assert_eq!(parsed.fields[1].field_type, "textarea");
    }

    #[test]
    fn request_input_rejects_invalid_arguments_with_offending_path() {
        expect_invalid(json!({}), "question");
        expect_invalid(json!({"question": "   "}), "question");
        expect_invalid(json!({"questions": "not array"}), "questions");
        expect_invalid(
            json!({"questions": []}),
            "questions: 1-4 questions required",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "a", "header": "A", "question": "Q?"},
                {"id": "b", "header": "B", "question": "Q?"},
                {"id": "c", "header": "C", "question": "Q?"},
                {"id": "d", "header": "D", "question": "Q?"},
                {"id": "e", "header": "E", "question": "Q?"}
            ]}),
            "questions: 1-4 questions required",
        );
        expect_invalid(json!({"questions": ["bad"]}), "questions[0]");
        expect_invalid(
            json!({"questions": [{"id": "Bad", "header": "H", "question": "Q?", "type": "text"}]}),
            "questions[0].id",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "dup", "header": "A", "question": "Q?", "type": "text"},
                {"id": "dup", "header": "B", "question": "Q?", "type": "text"}
            ]}),
            "questions[1].id",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "1234567890123", "question": "Q?", "type": "text"}
            ]}),
            "questions[0].header",
        );
        expect_invalid(
            json!({"questions": [{"id": "q", "header": "H", "question": "", "type": "text"}]}),
            "questions[0].question",
        );
        expect_invalid(
            json!({"questions": [{"id": "q", "header": "H", "question": "Q?", "type": "number"}]}),
            "questions[0].type",
        );
        expect_invalid(
            json!({"questions": [{"id": "q", "header": "H", "question": "Q?", "type": "choice"}]}),
            "questions[0].options: 2-6 options required",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "choice", "options": [{"label": "Only"}]}
            ]}),
            "questions[0].options: 2-6 options required",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "text", "options": [{"label": "A"}, {"label": "B"}]}
            ]}),
            "questions[0].options",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "confirm", "options": [{"label": "A"}, {"label": "B"}]}
            ]}),
            "questions[0].options",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "choice", "options": [{"label": ""}, {"label": "B"}]}
            ]}),
            "questions[0].options[0].label",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "choice", "options": [{"label": "A"}, {"label": "A"}]}
            ]}),
            "questions[0].options[1].label",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [{"label": "A", "description": "x".repeat(201)}, {"label": "B"}]
                }
            ]}),
            "questions[0].options[0].description",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [{"label": "A", "preview": "x".repeat(4001)}, {"label": "B"}]
                }
            ]}),
            "questions[0].options[0].preview",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [{"label": "A", "media": "not a reference"}, {"label": "B"}]
                }
            ]}),
            "questions[0].options[0].media",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [{"label": "A", "media": "@{a} @{b}"}, {"label": "B"}]
                }
            ]}),
            "questions[0].options[0].media",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [
                        {"label": "A", "recommended": true},
                        {"label": "B", "recommended": true}
                    ]
                }
            ]}),
            "questions[0].options",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "allowCustom": "no",
                    "options": [{"label": "A"}, {"label": "B"}]
                }
            ]}),
            "questions[0].allowCustom",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "multiSelect": "yes",
                    "options": [{"label": "A"}, {"label": "B"}]
                }
            ]}),
            "questions[0].multiSelect",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "text",
                    "multiSelect": true
                }
            ]}),
            "questions[0].multiSelect",
        );
        expect_invalid(
            json!({"questions": [
                {
                    "id": "q",
                    "header": "H",
                    "question": "Q?",
                    "type": "choice",
                    "options": [{"label": "A", "recommended": "yes"}, {"label": "B"}]
                }
            ]}),
            "questions[0].options[0].recommended",
        );
        expect_invalid(
            json!({"questions": [
                {"id": "q", "header": "H", "question": "Q?", "type": "text", "placeholder": 4}
            ]}),
            "questions[0].placeholder",
        );
    }

    #[test]
    fn request_input_reports_answered_custom_note_and_skipped_results() {
        let parsed = parse_request_input_arguments(&structured_request()).expect("valid call");
        let values = values_from(json!({
            "look": "Rain coat",
            "look.note": "Keep it dry",
            "details": "Bring a lantern",
            "confirm": "yes",
            "tags": ["night", "rain"]
        }));
        let result =
            build_request_input_result(parsed.question.as_deref(), &parsed.fields, &values);
        let value: Value = serde_json::from_str(&result).expect("result json");
        assert_eq!(value["status"], "answered");
        let answers = value["answers"].as_array().expect("answers");
        assert_eq!(answers.len(), 4);
        assert_eq!(answers[0]["id"], "look");
        assert_eq!(answers[0]["header"], "Look");
        assert_eq!(answers[0]["question"], "Which look?");
        assert_eq!(answers[0]["selected"], json!(["Rain coat"]));
        assert_eq!(answers[0]["text"], Value::Null);
        assert_eq!(answers[0]["custom"], Value::Null);
        assert_eq!(answers[0]["note"], "Keep it dry");
        assert_eq!(answers[1]["selected"], json!([]));
        assert_eq!(answers[1]["text"], "Bring a lantern");
        assert_eq!(answers[2]["selected"], json!(["yes"]));
        assert_eq!(answers[3]["selected"], json!(["night", "rain"]));

        let custom_values = values_from(json!({
            "look.custom": "Silk cloak",
            "look.note": "Prefer this",
            "confirm": "no"
        }));
        let custom_result = build_request_input_result(
            parsed.question.as_deref(),
            &parsed.fields,
            &custom_values,
        );
        let custom_value: Value = serde_json::from_str(&custom_result).expect("custom result json");
        assert_eq!(custom_value["answers"][0]["selected"], json!([]));
        assert_eq!(custom_value["answers"][0]["custom"], "Silk cloak");
        assert_eq!(custom_value["answers"][0]["note"], "Prefer this");
        assert_eq!(custom_value["answers"][0]["text"], Value::Null);
        assert_eq!(custom_value["answers"][2]["selected"], json!(["no"]));

        let skipped_values = values_from(json!({"skipped": true}));
        let skipped_result = build_request_input_result(
            parsed.question.as_deref(),
            &parsed.fields,
            &skipped_values,
        );
        let mut lines = skipped_result.lines();
        assert_eq!(
            serde_json::from_str::<Value>(lines.next().expect("skipped json line"))
                .expect("skipped json"),
            json!({"status": "skipped"})
        );
        assert!(
            skipped_result.contains("Never treat an unanswered question or silence as agreement.")
        );
    }

    #[test]
    fn request_input_result_uses_option_labels_and_nulls_absent_text() {
        let mut choice = QuestionField::new("look", "Look", "radio");
        choice.options = vec![
            QuestionOption::new("rain", "Rain coat"),
            QuestionOption::new("festival", "Festival robe"),
        ];
        choice.allow_custom = true;
        let details = QuestionField::new("details", "Details", "textarea");
        let values = values_from(json!({"look": "rain"}));
        let result = build_request_input_result(Some("Intro"), &[choice, details], &values);
        let value: Value = serde_json::from_str(&result).expect("result json");
        let answers = value["answers"].as_array().expect("answers");
        assert_eq!(answers[0]["selected"], json!(["Rain coat"]));
        assert_eq!(answers[0]["text"], Value::Null);
        assert_eq!(answers[0]["custom"], Value::Null);
        assert_eq!(answers[0]["note"], Value::Null);
        assert_eq!(answers[1]["selected"], json!([]));
        assert_eq!(answers[1]["text"], Value::Null);
        assert_eq!(answers[1]["custom"], Value::Null);
        assert_eq!(answers[1]["note"], Value::Null);
    }

    #[test]
    fn request_input_legacy_question_produces_single_text_answer() {
        let parsed = parse_request_input_arguments(&json!({"question": "Describe the scene"}))
            .expect("valid legacy call");
        assert!(parsed.fields.is_empty());
        let values = values_from(json!({"answer": "Rain on the inn door"}));
        let result =
            build_request_input_result(parsed.question.as_deref(), &parsed.fields, &values);
        let value: Value = serde_json::from_str(&result).expect("legacy result json");
        assert_eq!(value["status"], "answered");
        assert_eq!(
            value["answers"],
            json!([{
                "id": "answer",
                "header": "",
                "question": "Describe the scene",
                "selected": [],
                "text": "Rain on the inn door",
                "custom": null,
                "note": null
            }])
        );
    }
}
