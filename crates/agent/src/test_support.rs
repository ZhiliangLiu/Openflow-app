use std::sync::Arc;

use crate::codex::sandboxing::{CommandRequest, SandboxPolicy};
use crate::contracts::{
    AgentError, ExecutionEnvironment, ModelSelection, PatchFileView, WorkspaceFiles,
};
use crate::execution::SandboxedFiles;

pub async fn apply_patch(
    files: Arc<dyn WorkspaceFiles>,
    environment: ExecutionEnvironment,
    input: &str,
) -> Result<Vec<PatchFileView>, AgentError> {
    let patch = crate::codex::apply_patch::parse(input)?;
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

pub fn compaction_replacement() -> Result<Vec<serde_json::Value>, AgentError> {
    use serde_json::Value;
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
    document.append_compaction("summary", &kept, 10, None, "2026-01-01T00:00:03.000Z")?;
    Ok(document
        .compaction_replacement()
        .map(|values| values.to_vec())
        .unwrap_or_default())
}

pub fn reasoning_replay(
    part: &serde_json::Value,
    selection: &ModelSelection,
) -> Option<providers::ReasoningReplay> {
    crate::model_client::reasoning_replay(part, selection)
}

pub async fn run_command(
    environment: ExecutionEnvironment,
    argv: Vec<String>,
    cancel: types::CancellationToken,
) -> Result<CommandOutput, AgentError> {
    let result = crate::codex::sandboxing::run(
        CommandRequest {
            argv,
            working_directory: environment.root.clone(),
            environment: Vec::new(),
            timeout: Some(std::time::Duration::from_secs(10)),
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
