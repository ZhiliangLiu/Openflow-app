use std::sync::{Arc, Weak};

use serde_json::{Value, json};

use crate::contracts::{
    AgentError, AgentEvent, InternalRun, ModelSelection, QuestionAnswer, QuestionField,
    QuestionRequest, QuestionSink, ReportView, RunOptions, RunOutcome, RunSource, SessionDelivery,
    SessionHandle, SessionMessageRole, SubAgentStatus, SubAgentView, ToolContext, ToolError,
    ToolOutput, UserMessage,
};
use crate::modes;
use crate::runtime::{RunKind, RuntimeInner, SessionState, build_snapshot};
use crate::session::{SubAgentRecord, new_session_document, now_iso};

pub(crate) struct PlanTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
}

impl crate::contracts::Tool for PlanTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "exit_plan_mode",
            "仅在计划模式中使用。用 Markdown 一级标题开头提交完整计划，等待用户批准；用户要求继续规划时按反馈修订后重新提交。",
            json!({
                "type": "object",
                "properties": {
                    "plan": {"type": "string", "minLength": 1, "maxLength": 64000}
                },
                "required": ["plan"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("提交计划供用户评审")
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
            if !self
                .state
                .document
                .lock()
                .expect("agent document lock")
                .document
                .plan_active()
            {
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
            let request = QuestionRequest::new(
                context.run_id.clone(),
                context.session.clone(),
                "计划评审",
                plan.to_owned(),
            )
            .with_tool_call(call.call_id.clone())
            .with_fields(vec![
                QuestionField {
                    field: "decision".to_owned(),
                    title: "评审结果".to_owned(),
                    field_type: "radio".to_owned(),
                    options: vec!["approve".to_owned(), "reject".to_owned()],
                    required: true,
                },
                QuestionField {
                    field: "feedback".to_owned(),
                    title: "反馈".to_owned(),
                    field_type: "textarea".to_owned(),
                    options: Vec::new(),
                    required: false,
                },
            ]);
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
            let _ = self.run_id;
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
            "读取当前主对话的目标、状态、自动执行的轮数及引用。",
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
                &self
                    .state
                    .document
                    .lock()
                    .expect("agent document lock")
                    .document,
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
            "自动目标轮次内，在已核实完成时标记 completed，或因具体障碍无法继续时标记 blocked 并提供 reason。使用本轮目标的 id 与 revision。",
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

pub(crate) struct SubAgentTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) state: Arc<SessionState>,
    pub(crate) run_id: types::RunId,
    pub(crate) selection: ModelSelection,
}

impl crate::contracts::Tool for SubAgentTool {
    fn definition(&self) -> crate::contracts::ToolDefinition {
        crate::contracts::ToolDefinition::new(
            "subAgent",
            "把一个独立任务委派给子 Agent。子 Agent 拥有自己的会话，继承当前模型与授权上限，并将结果上报父会话。",
            json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "minLength": 1, "maxLength": 120},
                    "task": {"type": "string", "minLength": 1, "maxLength": 8000}
                },
                "required": ["name", "task"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("委派独立任务给子 Agent")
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
            let Some(inner) = self.inner.upgrade() else {
                return Err(ToolError::Failed("运行已结束".to_owned()));
            };
            let name = call
                .arguments
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty() && name.chars().count() <= 120)
                .ok_or_else(|| ToolError::InvalidArguments("name".to_owned()))?
                .to_owned();
            let task = call
                .arguments
                .get("task")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|task| !task.is_empty() && task.chars().count() <= 8000)
                .ok_or_else(|| ToolError::InvalidArguments("task".to_owned()))?
                .to_owned();
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let parent_file = self.state.handle.file().clone();
            let parent_cwd = {
                let document = self.state.document.lock().expect("agent document lock");
                document.document.cwd()
            };
            let file = crate::contracts::SessionFile::new();
            let record = SubAgentRecord {
                file: file.as_str().to_owned(),
                run_id: None,
                parent_file: parent_file.as_str().to_owned(),
                name: name.clone(),
                task: task.clone(),
                status: "running".to_owned(),
                result: None,
                provider_id: Some(self.selection.provider_id.clone()),
                model_id: Some(self.selection.model_id.clone()),
                thinking_level: Some(thinking_level_name(self.selection.thinking_level)),
            };
            let mut child_document = new_session_document(
                uuid::Uuid::new_v4().to_string(),
                parent_cwd,
                timestamp.clone(),
            );
            child_document.set_parent_session(parent_file.as_str());
            child_document.append_subagent_info(&record, &timestamp)?;
            let bytes = child_document.encode()?;
            inner
                .dependencies
                .sessions
                .create(self.state.handle.workspace().clone(), file.clone(), bytes)
                .await?;
            let child_handle = inner
                .clone()
                .open_session(self.state.handle.workspace().clone(), Some(file.clone()))
                .await?;
            let parent_record = record.clone();
            inner
                .commit(&self.state, |document| {
                    document.append_subagent(&parent_record, &timestamp)
                })
                .await?;
            self.state.publish(AgentEvent::SubAgent(SubAgentView {
                file: file.clone(),
                run_id: None,
                parent_file: parent_file.clone(),
                name: name.clone(),
                task: task.clone(),
                status: SubAgentStatus::Running,
                result: None,
                provider_id: Some(self.selection.provider_id.clone()),
                model_id: Some(self.selection.model_id.clone()),
                thinking_level: Some(self.selection.thinking_level),
            }));
            let Some(child_state) = inner.session_state(&child_handle) else {
                return Err(ToolError::Failed("子会话不可用".to_owned()));
            };
            let mut receiver = child_state.events.subscribe();
            let parent_state = self.state.clone();
            let child_file = file.clone();
            let parent_run_id = self.run_id.clone();
            let forward_stop = Arc::new(tokio::sync::Notify::new());
            let forward_stop_task = forward_stop.clone();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = forward_stop_task.notified() => break,
                        delivery = receiver.recv() => match delivery {
                            Ok(SessionDelivery::Event { event, .. }) => {
                                parent_state.publish(AgentEvent::SubAgentEvent {
                                    file: child_file.clone(),
                                    run_id: parent_run_id.clone(),
                                    event: Box::new(event),
                                });
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
            });
            let child_run_id = types::RunId::new();
            let internal = InternalRun {
                run_id: child_run_id.clone(),
                workspace: self.state.handle.workspace().clone(),
                session: child_handle.clone(),
                source: RunSource::SubAgent {
                    parent_run_id: self.run_id.clone(),
                },
            };
            let options = RunOptions::new(self.selection.clone());
            let run_handle = inner
                .prepare(
                    child_state,
                    internal,
                    UserMessage::new(task.clone()),
                    options,
                    RunKind::Chat,
                )
                .map_err(|error| ToolError::Failed(error.code().to_owned()))?;
            if let Err(error) = run_handle.start() {
                return Err(ToolError::Failed(error.code().to_owned()));
            }
            let outcome = run_handle.completion().await;
            forward_stop.notify_one();
            let status = match &outcome {
                RunOutcome::Completed => "completed",
                RunOutcome::Cancelled | RunOutcome::Interrupted => "cancelled",
                RunOutcome::Limited(_) => "limited",
                RunOutcome::Failed(_) | RunOutcome::ResultUnknown(_) => "error",
            };
            let result = subagent_result(&child_handle, &inner);
            let finished = SubAgentRecord {
                run_id: Some(child_run_id.to_string()),
                status: status.to_owned(),
                result: Some(result.clone()),
                ..record
            };
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let _ = inner
                .commit(&self.state, |document| {
                    document.append_subagent(&finished, &timestamp)
                })
                .await;
            self.state.publish(AgentEvent::SubAgent(SubAgentView {
                file: file.clone(),
                run_id: Some(child_run_id),
                parent_file,
                name,
                task,
                status: subagent_status(status),
                result: Some(result.clone()),
                provider_id: finished.provider_id.clone(),
                model_id: finished.model_id.clone(),
                thinking_level: Some(self.selection.thinking_level),
            }));
            if matches!(outcome, RunOutcome::Completed) {
                Ok(ToolOutput::text(result))
            } else if matches!(outcome, RunOutcome::Cancelled) {
                Err(ToolError::Cancelled)
            } else {
                Err(ToolError::Failed(result))
            }
        })
    }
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
            "把重要进展或最终结论上报父 Agent。上报是任务反馈，不代表用户新增授权。",
            json!({
                "type": "object",
                "properties": {
                    "content": {"type": "string", "minLength": 1, "maxLength": 16000}
                },
                "required": ["content"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("向父 Agent 上报进展或结论")
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_access(crate::contracts::ToolAccess::ReadOnly)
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
            let (parent_file, name) = {
                let document = self.state.document.lock().expect("agent document lock");
                let info = document.document.subagent_info();
                let Some(info) = info else {
                    return Err(ToolError::Failed("当前会话不是子 Agent".to_owned()));
                };
                let record: SubAgentRecord = serde_json::from_value(info)
                    .map_err(|_| ToolError::Failed("子 Agent 信息无效".to_owned()))?;
                let parent = crate::contracts::SessionFile::parse(&record.parent_file)
                    .map_err(|_| ToolError::Failed("父会话无效".to_owned()))?;
                (parent, record.name)
            };
            let parent_handle = inner
                .clone()
                .open_session(
                    self.state.handle.workspace().clone(),
                    Some(parent_file.clone()),
                )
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
                "name": name,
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
                name,
                content: content.clone(),
            }));
            let _ = self.run_id;
            Ok(ToolOutput::text("已上报"))
        })
    }
}

fn thinking_level_name(level: providers::ThinkingLevel) -> String {
    level.as_str().to_owned()
}

fn subagent_status(status: &str) -> SubAgentStatus {
    match status {
        "completed" => SubAgentStatus::Completed,
        "error" => SubAgentStatus::Error,
        "limited" => SubAgentStatus::Limited,
        "cancelled" => SubAgentStatus::Cancelled,
        "inputRequired" => SubAgentStatus::InputRequired,
        _ => SubAgentStatus::Running,
    }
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
}
