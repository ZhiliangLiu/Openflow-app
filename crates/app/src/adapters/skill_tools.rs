use std::sync::Weak;

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation,
    ToolOutput,
};
use serde_json::{Value, json};

use crate::adapters::skill_catalog::read_skill_content;
use crate::{AppHandle, PortFuture, Shared};

const MAX_BATCH_SKILLS: usize = 8;

pub(crate) struct ReadSkillTool {
    handle: Weak<Shared>,
}

impl ReadSkillTool {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl Tool for ReadSkillTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "read_skill",
            "Read one or more built-in or installed skills by name in a single call.",
            json!({
                "type": "object",
                "properties": {
                    "names": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "minItems": 1,
                        "maxItems": MAX_BATCH_SKILLS
                    },
                    "reference": {
                        "type": "string",
                        "description": "Optional relative reference file path inside a single requested skill."
                    }
                },
                "required": ["names"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let names = call
                .arguments
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("names".to_owned()))?;
            if names.is_empty() || names.len() > MAX_BATCH_SKILLS {
                return Err(ToolError::InvalidArguments("names".to_owned()));
            }
            let mut requested = Vec::with_capacity(names.len());
            for item in names {
                let Some(name) = item
                    .as_str()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                else {
                    return Err(ToolError::InvalidArguments("names".to_owned()));
                };
                requested.push(name.to_owned());
            }
            let reference = call
                .arguments
                .get("reference")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            if reference.is_some() && requested.len() > 1 {
                return Err(ToolError::InvalidArguments("reference".to_owned()));
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(ToolError::Failed("app.closed".to_owned()));
            };
            let mut results = Vec::with_capacity(requested.len());
            let mut missing = Vec::new();
            for name in requested {
                match read_skill_content(
                    &handle,
                    context.session.workspace(),
                    &name,
                    reference.as_deref(),
                    &context.cancel,
                )
                .await
                {
                    Ok(Some(document)) => {
                        results.push(json!({
                            "name": document.name,
                            "scope": document.scope,
                            "location": document.location,
                            "content": document.content,
                        }));
                    }
                    Ok(None) => {
                        missing.push(name);
                    }
                    Err(agent::AgentError::Cancelled) => return Err(ToolError::Cancelled),
                    Err(_) => return Err(ToolError::Failed("skill.read_failed".to_owned())),
                }
            }
            let payload = json!({
                "skills": results,
                "missing": missing,
            });
            let text = serde_json::to_string_pretty(&payload)
                .map_err(|_| ToolError::Failed("skill.serialize_failed".to_owned()))?;
            Ok(ToolOutput::text(text))
        })
    }
}
