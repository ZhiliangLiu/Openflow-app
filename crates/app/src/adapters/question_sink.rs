use std::sync::{Arc, Weak};

use agent::{
    AgentError, ApprovalDecision as AgentApprovalDecision, ApprovalRequest as AgentApprovalRequest,
    MessagePart, QuestionAnswer, QuestionField, QuestionRequest, QuestionSink, SessionSnapshot,
    ToolScope, ToolStatus,
};
use types::CancellationToken;

use crate::adapters::run_admission::{ActiveRunBinding, AgentManager, RunRegistry};
use crate::tasks::QuestionValidator;
use crate::{
    AppError, AppHandle, ApprovalDecision, ApprovalRequest, PortFuture, Shared, app_error,
};

pub(crate) struct AppQuestionSink {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
}

impl AppQuestionSink {
    pub(crate) fn new(handle: Weak<Shared>, runs: Arc<RunRegistry>) -> Self {
        Self { handle, runs }
    }
}

impl QuestionSink for AppQuestionSink {
    fn ask(
        &self,
        request: QuestionRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::QuestionInvalid);
            };
            let Some(active) = self.runs.get(&request.run_id) else {
                return Err(AgentError::QuestionInvalid);
            };
            if active.scope == ToolScope::Scheduled {
                return Err(AgentError::QuestionInvalid);
            }
            let timeout = request.timeout;
            let validator = build_question_validator(request.fields.clone());
            let (id, receiver) = handle.register_question(
                Some(active.project_id),
                Some(active.project_summary),
                Some(active.task_id),
                Some(active.execution_id),
                request,
                Some(validator),
            );
            let outcome = if let Some(limit) = timeout {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::Cancelled);
                    }
                    _ = tokio::time::sleep(limit) => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::QuestionInvalid);
                    }
                    response = receiver => response,
                }
            } else {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::Cancelled);
                    }
                    response = receiver => response,
                }
            };
            match outcome {
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(_)) | Err(_) => Err(AgentError::QuestionInvalid),
            }
        })
    }

    fn approve<'a>(
        &'a self,
        request: AgentApprovalRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<AgentApprovalDecision, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::ApprovalInvalid);
            };
            let current_project_id = {
                let state = handle.state();
                state.project.as_ref().map(|project| project.id)
            };
            let matched = match request.run_id().and_then(|run_id| {
                self.runs
                    .for_approval(None, Some(run_id))
                    .map(|binding| (binding, false))
            }) {
                Some(matched) => Some(matched),
                None => resolve_approval_binding(&handle, &self.runs, request.call_id()).await,
            };
            let (active, snapshot_scheduled) = match matched {
                Some((binding, scheduled)) => (binding, scheduled),
                None => {
                    let Some(binding) = self.runs.for_approval(current_project_id, None) else {
                        return Err(AgentError::ApprovalInvalid);
                    };
                    (binding, false)
                }
            };
            if active.scope == ToolScope::Scheduled || snapshot_scheduled {
                return Ok(AgentApprovalDecision::Denied);
            }
            if current_project_id != Some(active.project_id) {
                return Err(AgentError::ApprovalInvalid);
            }
            let app_request = match request {
                AgentApprovalRequest::Command(approval) => {
                    ApprovalRequest::AgentCommand { approval }
                }
                AgentApprovalRequest::Patch(approval) => ApprovalRequest::AgentPatch { approval },
                _ => return Err(AgentError::ApprovalInvalid),
            };
            let (id, receiver) = handle.register_agent_approval(
                Some(active.project_id),
                Some(active.project_summary),
                Some(active.task_id),
                Some(active.execution_id),
                Some(active.session),
                app_request,
            );
            let outcome = tokio::select! {
                _ = cancel.cancelled() => {
                    handle.remove_pending_agent_approval(&id);
                    return Err(AgentError::Cancelled);
                }
                response = receiver => response,
            };
            match outcome {
                Ok(Ok(ApprovalDecision::Approve)) => Ok(AgentApprovalDecision::Approved),
                Ok(Ok(ApprovalDecision::Deny)) => Ok(AgentApprovalDecision::Denied),
                Ok(Ok(ApprovalDecision::Abort)) => Ok(AgentApprovalDecision::Abort),
                Ok(Err(_)) | Err(_) => Err(AgentError::ApprovalInvalid),
            }
        })
    }
}

async fn resolve_approval_binding(
    handle: &AppHandle,
    runs: &RunRegistry,
    call_id: &str,
) -> Option<(ActiveRunBinding, bool)> {
    let manager = AgentManager::for_handle(handle).ok()?;
    for binding in runs.active_bindings() {
        let Ok((snapshot, _)) = manager.runtime().subscribe(&binding.session).await else {
            continue;
        };
        if snapshot.run_id.as_ref() == Some(&binding.run_id)
            && snapshot_has_running_call(&snapshot, call_id)
        {
            let resolved = runs.for_approval(None, Some(&binding.run_id))?;
            return Some((resolved, snapshot.scheduled));
        }
    }
    None
}

fn snapshot_has_running_call(snapshot: &SessionSnapshot, call_id: &str) -> bool {
    snapshot.messages.iter().rev().any(|message| {
        message.parts.iter().rev().any(|part| {
            matches!(
                part,
                MessagePart::Tool { call, .. }
                    if call.id == call_id && call.status == ToolStatus::Running
            )
        })
    })
}

fn build_question_validator(fields: Vec<QuestionField>) -> QuestionValidator {
    Arc::new(move |answer: &QuestionAnswer| -> Result<(), AppError> {
        for field in &fields {
            let value = answer.values.get(&field.field);
            if field.required {
                let missing = match value {
                    None | Some(serde_json::Value::Null) => true,
                    Some(serde_json::Value::String(text)) => text.trim().is_empty(),
                    Some(serde_json::Value::Array(items)) => items.is_empty(),
                    Some(_) => false,
                };
                if missing {
                    return Err(app_error("agent.question_invalid"));
                }
            }
            if !field.options.is_empty()
                && let Some(serde_json::Value::String(selected)) = value
                && !field.options.iter().any(|option| option == selected)
            {
                return Err(app_error("agent.question_invalid"));
            }
        }
        Ok(())
    })
}
