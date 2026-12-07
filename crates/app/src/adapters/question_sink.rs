use std::sync::{Arc, Weak};

use agent::{
    AgentError, ApprovalDecision as AgentApprovalDecision, ApprovalRequest as AgentApprovalRequest,
    QuestionAnswer, QuestionField, QuestionRequest, QuestionSink, ToolScope,
};
use types::CancellationToken;

use crate::adapters::run_admission::RunRegistry;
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
            let Some(active) = self.runs.latest_for_approval(current_project_id) else {
                return Err(AgentError::ApprovalInvalid);
            };
            if active.scope == ToolScope::Scheduled {
                return Ok(AgentApprovalDecision::Denied);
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
