use std::sync::{Arc, Weak};

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation,
    ToolOutput,
};
use serde_json::{Value, json};

use crate::adapters::run_admission::RunRegistry;
use crate::prompt_help::validate_proposed_prompt;
use crate::{AppHandle, PortFuture, PromptProposalDiagnostic, Shared};

pub(crate) struct ProposePromptTool {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
}

impl ProposePromptTool {
    pub(crate) fn new(handle: Weak<Shared>, runs: Arc<RunRegistry>) -> Self {
        Self { handle, runs }
    }
}

fn diagnostic_json(diagnostic: &PromptProposalDiagnostic) -> Value {
    json!({
        "code": diagnostic.code(),
        "severity": diagnostic.severity(),
        "message": diagnostic.message(),
        "field": diagnostic.field(),
        "expected": diagnostic.expected(),
        "range": diagnostic
            .range()
            .map(|range| json!([range.start, range.end])),
    })
}

impl Tool for ProposePromptTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "propose_prompt",
            "Propose the complete updated prompt for the target generation node. The user decides whether to accept it.",
            json!({
                "type": "object",
                "properties": {
                    "prompt": {
                        "type": "string",
                        "description": "Complete proposed prompt in Openflow @{...} DSL."
                    },
                    "summary": {
                        "type": "string",
                        "description": "One short sentence describing the change, in the user's language."
                    }
                },
                "required": ["prompt"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            if context.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let prompt = call
                .arguments
                .get("prompt")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("prompt".to_owned()))?
                .to_owned();
            let summary = match call.arguments.get("summary") {
                None | Some(Value::Null) => None,
                Some(Value::String(summary)) => {
                    let trimmed = summary.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_owned())
                }
                Some(_) => return Err(ToolError::InvalidArguments("summary".to_owned())),
            };
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(ToolError::Failed("app.shutdown_in_progress".to_owned()));
            };
            let Some(binding) = self.runs.get(&context.run_id) else {
                return Err(ToolError::Failed(
                    "app.prompt_help_tool_context_missing".to_owned(),
                ));
            };
            let Some(prompt_help) = binding.prompt_help else {
                return Err(ToolError::Failed(
                    "app.prompt_help_tool_context_missing".to_owned(),
                ));
            };
            if binding.session.file() != context.session.file()
                || context.session.file().prompt_help_node() != Some(prompt_help.node.as_str())
            {
                return Err(ToolError::Failed(
                    "app.prompt_help_tool_context_missing".to_owned(),
                ));
            }
            let validation = validate_proposed_prompt(
                &handle,
                &context.session,
                &prompt_help.node,
                &prompt,
            )
            .await
            .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
            let status = if validation.blocking.is_empty() {
                "valid"
            } else {
                "invalid"
            };
            let payload = json!({
                "status": status,
                "node": prompt_help.node.as_str(),
                "basePrompt": prompt_help.base_prompt,
                "summary": summary,
                "diagnostics": validation
                    .blocking
                    .iter()
                    .map(diagnostic_json)
                    .collect::<Vec<_>>(),
                "warnings": validation
                    .warnings
                    .iter()
                    .map(diagnostic_json)
                    .collect::<Vec<_>>(),
            });
            let text = serde_json::to_string(&payload)
                .map_err(|_| ToolError::Failed("agent.invalid_command".to_owned()))?;
            if validation.blocking.is_empty() {
                Ok(ToolOutput::text(text))
            } else {
                Ok(ToolOutput::failure(text))
            }
        })
    }
}
