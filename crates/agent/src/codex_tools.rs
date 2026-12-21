use std::collections::{HashMap, VecDeque};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use serde_json::{Value, json};

use crate::contracts::{
    AgentApprovalPolicy, AgentError, ApprovalDecision, ApprovalRequest, CommandApproval,
    ExecutionHost, ExecutionRequest, PatchApproval, Tool, ToolAccess, ToolContext, ToolDefinition,
    ToolError, ToolInvocation, ToolOutput, ToolScope,
};
use crate::execution::SandboxedFiles;
use crate::patch;
use crate::runtime::{RuntimeInner, SandboxedCommandAutoApprove, SessionKey, SessionState};
use crate::sandbox::{self, SandboxPolicy};
use crate::session::now_iso;

const DEFAULT_YIELD_MS: u64 = 10_000;
const MAX_YIELD_MS: u64 = 600_000;
const MAX_OUTPUT_CHARS: usize = 24_000;
const MAX_CAPTURE_HEAD_BYTES: usize = 512 * 1024;
const MAX_CAPTURE_TAIL_BYTES: usize = 512 * 1024;
const UPDATE_PLAN_GUIDELINE: &str = "Use update_plan with a short actionable checklist for complex multi-stage work with dependencies or meaningful milestones, or when the user asks for progress tracking. Skip it by default for simple requests, direct edits, and repetitive batch operations. Keep one step in progress while working, update at milestones, and avoid per-call updates. update_plan is optional, requires no plan approval, grants no permissions, and never bypasses approvals.";

#[derive(Default)]
pub(crate) struct BoundedOutput {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    truncated: bool,
}

impl BoundedOutput {
    fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let head_remaining = MAX_CAPTURE_HEAD_BYTES.saturating_sub(self.head.len());
        let (head_slice, rest) = if head_remaining >= bytes.len() {
            (bytes, &[][..])
        } else {
            bytes.split_at(head_remaining)
        };
        if !head_slice.is_empty() {
            self.head.extend_from_slice(head_slice);
        }
        if rest.is_empty() {
            return;
        }
        if rest.len() >= MAX_CAPTURE_TAIL_BYTES {
            self.truncated = true;
            self.tail.clear();
            let start = rest.len() - MAX_CAPTURE_TAIL_BYTES;
            self.tail.extend(&rest[start..]);
            return;
        }
        let overflow = self
            .tail
            .len()
            .saturating_add(rest.len())
            .saturating_sub(MAX_CAPTURE_TAIL_BYTES);
        if overflow > 0 {
            self.truncated = true;
            self.tail.drain(..overflow);
        }
        self.tail.extend(rest);
    }

    fn take_text(&mut self, limit: usize) -> String {
        let head = std::mem::take(&mut self.head);
        let tail: Vec<u8> = self.tail.drain(..).collect();
        let was_truncated = std::mem::replace(&mut self.truncated, false);
        if !was_truncated {
            let mut combined = head;
            combined.extend_from_slice(&tail);
            return truncate(&String::from_utf8_lossy(&combined), limit);
        }
        let head_text = String::from_utf8_lossy(&head);
        let tail_text = String::from_utf8_lossy(&tail);
        let half = limit / 2;
        let head_part: String = head_text.chars().take(half).collect();
        let tail_part: String = tail_text
            .chars()
            .rev()
            .take(half)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        format!("{head_part}\n\n[输出已截断]\n\n{tail_part}")
    }
}

pub(crate) struct ExecCommandTool {
    host: Arc<dyn ExecutionHost>,
    questions: Arc<dyn crate::contracts::QuestionSink>,
    workspace: crate::contracts::WorkspaceId,
    run_id: types::RunId,
    scope: ToolScope,
    sessions: CommandSessions,
    approval_policies: SandboxedCommandAutoApprove,
    approval_session: Option<SessionKey>,
}

pub(crate) struct WriteStdinTool {
    sessions: CommandSessions,
}

pub(crate) struct ApplyPatchTool {
    host: Arc<dyn ExecutionHost>,
    questions: Arc<dyn crate::contracts::QuestionSink>,
    workspace: crate::contracts::WorkspaceId,
    run_id: types::RunId,
    scope: ToolScope,
    approval_policies: SandboxedCommandAutoApprove,
    approval_session: Option<SessionKey>,
}

pub(crate) struct ViewImageTool {
    host: Arc<dyn ExecutionHost>,
    workspace: crate::contracts::WorkspaceId,
    run_id: types::RunId,
    scope: ToolScope,
}

pub(crate) struct ToolSearchTool {
    tools: Vec<(String, String)>,
}

pub(crate) struct UpdatePlanTool {
    inner: std::sync::Weak<RuntimeInner>,
    state: Arc<SessionState>,
}

pub(crate) struct CommandSession {
    child: Child,
    stdout: Arc<Mutex<BoundedOutput>>,
    stderr: Arc<Mutex<BoundedOutput>>,
    stdout_handle: Option<std::thread::JoinHandle<()>>,
    stderr_handle: Option<std::thread::JoinHandle<()>>,
    started: Instant,
    run_id: types::RunId,
    sandboxed: bool,
}

pub(crate) type CommandSessions = Arc<tokio::sync::Mutex<HashMap<String, CommandSession>>>;

pub(crate) fn command_sessions() -> CommandSessions {
    Arc::new(tokio::sync::Mutex::new(HashMap::new()))
}

impl ExecCommandTool {
    pub(crate) fn new(
        host: Arc<dyn ExecutionHost>,
        questions: Arc<dyn crate::contracts::QuestionSink>,
        workspace: crate::contracts::WorkspaceId,
        run_id: types::RunId,
        scope: ToolScope,
        sessions: CommandSessions,
    ) -> Self {
        Self {
            host,
            questions,
            workspace,
            run_id,
            scope,
            sessions,
            approval_policies: SandboxedCommandAutoApprove::default(),
            approval_session: None,
        }
    }

    pub(crate) fn with_approval_policies(
        mut self,
        approval_policies: SandboxedCommandAutoApprove,
        session: SessionKey,
    ) -> Self {
        self.approval_policies = approval_policies;
        self.approval_session = Some(session);
        self
    }

    fn approval_policy(&self) -> AgentApprovalPolicy {
        self.approval_session
            .as_ref()
            .map(|session| self.approval_policies.policy(session))
            .unwrap_or_default()
    }
}

impl WriteStdinTool {
    pub(crate) fn new(sessions: CommandSessions) -> Self {
        Self { sessions }
    }
}

impl ApplyPatchTool {
    pub(crate) fn new(
        host: Arc<dyn ExecutionHost>,
        questions: Arc<dyn crate::contracts::QuestionSink>,
        workspace: crate::contracts::WorkspaceId,
        run_id: types::RunId,
        scope: ToolScope,
    ) -> Self {
        Self {
            host,
            questions,
            workspace,
            run_id,
            scope,
            approval_policies: SandboxedCommandAutoApprove::default(),
            approval_session: None,
        }
    }

    pub(crate) fn with_approval_policies(
        mut self,
        approval_policies: SandboxedCommandAutoApprove,
        session: SessionKey,
    ) -> Self {
        self.approval_policies = approval_policies;
        self.approval_session = Some(session);
        self
    }

    fn approval_policy(&self) -> AgentApprovalPolicy {
        self.approval_session
            .as_ref()
            .map(|session| self.approval_policies.policy(session))
            .unwrap_or_default()
    }
}

impl ViewImageTool {
    pub(crate) fn new(
        host: Arc<dyn ExecutionHost>,
        workspace: crate::contracts::WorkspaceId,
        run_id: types::RunId,
        scope: ToolScope,
    ) -> Self {
        Self {
            host,
            workspace,
            run_id,
            scope,
        }
    }
}

impl ToolSearchTool {
    pub(crate) fn new(tools: Vec<(String, String)>) -> Self {
        Self { tools }
    }
}

impl UpdatePlanTool {
    pub(crate) fn new(inner: std::sync::Weak<RuntimeInner>, state: Arc<SessionState>) -> Self {
        Self { inner, state }
    }
}

impl Tool for ExecCommandTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "exec_command",
            "Run a shell command on macOS inside a sandbox. Use workdir for a directory inside the workspace. Commands that are not known-safe require user approval. Network access is denied. Do not leave temporary scripts in the workspace; use stdin or $TMPDIR for scratch files. cmd is required: pass a shell string (e.g. \"ls -la\") or a real argv string array (e.g. [\"ls\", \"-la\"]). Do not use a command field, a JSON-encoded array string, or nested arrays.",
            json!({
                "type": "object",
                "properties": {
                    "cmd": {
                        "description": "Required. Shell command string, or argv string array with the program first. Do not pass a JSON-encoded array string or nested arrays.",
                        "oneOf": [
                            {"type": "string", "minLength": 1},
                            {"type": "array", "items": {"type": "string"}, "minItems": 1}
                        ]
                    },
                    "workdir": {"type": "string"},
                    "yield_time_ms": {"type": "integer", "minimum": 0, "maximum": 600000},
                    "max_output_chars": {"type": "integer", "minimum": 256, "maximum": 200000},
                    "sandbox_permissions": {
                        "type": "string",
                        "enum": ["use_default", "require_escalated"]
                    },
                    "justification": {"type": "string"}
                },
                "required": ["cmd"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
        .with_guideline("Do not create temporary scripts, one-off test helper files, or draft files in the project directory; prefer inline commands or stdin (for example, python3 - <<'EOF'). Write temporary scripts or intermediate files to $TMPDIR, which is writable and cleaned up after the run. If you created any temporary files in the workspace, remove them before finishing.")
    }

    fn argument_error(&self, arguments: &Value) -> Option<String> {
        command_argv(arguments).err()
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let argv = command_argv(&call.arguments).map_err(ToolError::InvalidArguments)?;
            let requested_unsandboxed = call
                .arguments
                .get("sandbox_permissions")
                .and_then(Value::as_str)
                == Some("require_escalated");
            let approval_policy = self.approval_policy();
            let Some(unsandboxed) = resolve_unsandboxed(
                self.scope,
                context.plan_active(),
                requested_unsandboxed,
                approval_policy,
            ) else {
                return Ok(ToolOutput::failure("当前运行不允许脱离沙箱"));
            };
            if !sandbox::available() {
                return Err(ToolError::Failed("agent.sandbox_unavailable".to_owned()));
            }
            let environment = self
                .host
                .environment(
                    ExecutionRequest::new(self.workspace.clone(), self.run_id.clone(), self.scope),
                    context.cancel.clone(),
                )
                .await?;
            let working_directory = workdir(&call.arguments, &environment.root)?;
            let sandbox_policy = if context.plan_active() || self.scope == ToolScope::Scheduled {
                SandboxPolicy::ReadOnly
            } else {
                SandboxPolicy::WorkspaceWrite
            };
            let needs_approval = command_needs_approval(
                self.scope,
                unsandboxed,
                context.plan_active(),
                &argv,
                approval_policy,
            );
            if needs_approval {
                let approval = ApprovalRequest::Command(
                    CommandApproval::new(
                        call.call_id.clone(),
                        argv.clone(),
                        working_directory.display().to_string(),
                    )
                    .with_unsandboxed(unsandboxed)
                    .with_run_id(self.run_id.clone())
                    .with_optional_reason(
                        call.arguments
                            .get("justification")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    ),
                );
                match self
                    .questions
                    .approve(approval, context.cancel.clone())
                    .await?
                {
                    ApprovalDecision::Approved => {}
                    ApprovalDecision::Denied => {
                        return Ok(ToolOutput::failure("命令未获批准"));
                    }
                    ApprovalDecision::Abort => return Err(ToolError::Cancelled),
                }
            }
            let timeout = call
                .arguments
                .get("yield_time_ms")
                .and_then(Value::as_u64)
                .map(|value| Duration::from_millis(value.min(MAX_YIELD_MS)));
            let output_limit = call
                .arguments
                .get("max_output_chars")
                .and_then(Value::as_u64)
                .map(|value| value.clamp(256, 200_000) as usize)
                .unwrap_or(MAX_OUTPUT_CHARS);
            let mut command = Command::new("/usr/bin/sandbox-exec");
            if unsandboxed {
                command = Command::new(
                    argv.first()
                        .ok_or_else(|| ToolError::InvalidArguments("cmd".to_owned()))?,
                );
            }
            if !unsandboxed {
                command.arg("-p");
                command.arg(sandbox::build_profile(sandbox_policy, &environment));
                command.arg("--");
                command.arg(
                    argv.first()
                        .ok_or_else(|| ToolError::InvalidArguments("cmd".to_owned()))?,
                );
            }
            for argument in argv.iter().skip(1) {
                command.arg(argument);
            }
            command
                .current_dir(&working_directory)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(unix)]
            command.process_group(0);
            command.env_clear();
            for (key, value) in sandbox::environment_from(&environment) {
                command.env(key, value);
            }
            let child = command
                .spawn()
                .map_err(|_| ToolError::Failed("命令启动失败".to_owned()))?;
            let mut child = ChildGuard::new(child);
            let stdout = Arc::new(Mutex::new(BoundedOutput::default()));
            let stderr = Arc::new(Mutex::new(BoundedOutput::default()));
            let mut stdout_handle = capture(child.child_mut()?.stdout.take(), stdout.clone())?;
            let mut stderr_handle = capture(child.child_mut()?.stderr.take(), stderr.clone())?;
            let session_id = call.call_id.clone();
            let deadline =
                Instant::now() + timeout.unwrap_or(Duration::from_millis(DEFAULT_YIELD_MS));
            loop {
                if context.cancel.is_cancelled() {
                    if let Some(exited) = child.take() {
                        terminate_in_background(exited).await;
                    }
                    return Err(ToolError::Cancelled);
                }
                match child.child_mut()?.try_wait() {
                    Ok(Some(status)) => {
                        let exited = child.take();
                        drop(exited);
                        join_capture_handles(stdout_handle.take(), stderr_handle.take()).await;
                        let stdout = take_text(&stdout, output_limit);
                        let stderr = take_text(&stderr, output_limit);
                        let code = status.code();
                        let signal = exit_signal(&status);
                        return Ok(command_output(
                            code,
                            signal,
                            &stdout,
                            &stderr,
                            false,
                            false,
                            !unsandboxed,
                        ));
                    }
                    Ok(None) => {}
                    Err(_) => return Err(ToolError::Failed("命令状态未知".to_owned())),
                }
                if Instant::now() >= deadline {
                    let partial_stdout = take_text(&stdout, output_limit);
                    let partial_stderr = take_text(&stderr, output_limit);
                    self.sessions.lock().await.insert(
                        session_id.clone(),
                        CommandSession {
                            child: child
                                .take()
                                .ok_or_else(|| ToolError::Failed("命令状态未知".to_owned()))?,
                            stdout: stdout.clone(),
                            stderr: stderr.clone(),
                            stdout_handle: stdout_handle.take(),
                            stderr_handle: stderr_handle.take(),
                            started: Instant::now(),
                            run_id: self.run_id.clone(),
                            sandboxed: !unsandboxed,
                        },
                    );
                    let mut output = command_output(
                        None,
                        None,
                        &partial_stdout,
                        &partial_stderr,
                        false,
                        true,
                        !unsandboxed,
                    );
                    output.details = Some(json!({
                        "sessionId": session_id,
                        "running": true,
                        "sandboxed": !unsandboxed,
                        "stdoutBytes": partial_stdout.len(),
                        "stderrBytes": partial_stderr.len(),
                    }));
                    let body = format!(
                        "命令仍在运行，session_id: {session_id}\n{}",
                        output.text_content()
                    );
                    return Ok(ToolOutput::text(body).with_details(
                        output
                            .details
                            .unwrap_or_else(|| json!({"sessionId": session_id, "running": true})),
                    ));
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
    }
}

struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn child_mut(&mut self) -> Result<&mut Child, ToolError> {
        self.child
            .as_mut()
            .ok_or_else(|| ToolError::Failed("命令状态未知".to_owned()))
    }

    fn take(&mut self) -> Option<Child> {
        self.child.take()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || terminate(&mut child));
            } else {
                terminate(&mut child);
            }
        }
    }
}

pub(crate) async fn kill_sessions_for_run(sessions: &CommandSessions, run_id: &types::RunId) {
    let removed = {
        let mut sessions = sessions.lock().await;
        let ids = sessions
            .iter()
            .filter(|(_, session)| session.run_id == *run_id)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(session) = sessions.remove(&id) {
                removed.push(session);
            }
        }
        removed
    };
    for mut session in removed {
        if let Err(error) = tokio::task::spawn_blocking(move || terminate(&mut session.child)).await
        {
            logging::debug!(error = %error, "agent.command_cleanup_join_failed");
        }
    }
}

async fn terminate_in_background(mut child: Child) {
    if let Err(error) = tokio::task::spawn_blocking(move || terminate(&mut child)).await {
        logging::debug!(error = %error, "agent.command_cleanup_join_failed");
    }
}

impl Tool for WriteStdinTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "write_stdin",
            "Write characters to a running exec_command session and return new output.",
            json!({
                "type": "object",
                "properties": {
                    "session_id": {"type": "string", "minLength": 1},
                    "chars": {"type": "string"},
                    "yield_time_ms": {"type": "integer", "minimum": 0, "maximum": 600000},
                    "max_output_chars": {"type": "integer", "minimum": 256, "maximum": 200000}
                },
                "required": ["session_id"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let session_id = call
                .arguments
                .get("session_id")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("session_id".to_owned()))?;
            let chars = call
                .arguments
                .get("chars")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let yield_time = call
                .arguments
                .get("yield_time_ms")
                .and_then(Value::as_u64)
                .map(|value| Duration::from_millis(value.min(MAX_YIELD_MS)))
                .unwrap_or(Duration::from_millis(DEFAULT_YIELD_MS));
            let output_limit = call
                .arguments
                .get("max_output_chars")
                .and_then(Value::as_u64)
                .map(|value| value.clamp(256, 200_000) as usize)
                .unwrap_or(MAX_OUTPUT_CHARS);
            if context.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let stdin_to_write = {
                let mut sessions = self.sessions.lock().await;
                let Some(session) = sessions.get_mut(session_id) else {
                    return Ok(ToolOutput::failure("命令会话不存在"));
                };
                if session.run_id != context.run_id {
                    return Ok(ToolOutput::failure("命令会话不存在"));
                }
                if !chars.is_empty() {
                    session.child.stdin.take()
                } else {
                    None
                }
            };
            if let Some(mut stdin) = stdin_to_write {
                let bytes = chars.as_bytes().to_vec();
                let mut write_task = tokio::task::spawn_blocking(move || {
                    let result = stdin.write_all(&bytes).and_then(|()| stdin.flush());
                    (stdin, result)
                });
                let write_result = tokio::select! {
                    result = &mut write_task => result,
                    _ = context.cancel.cancelled() => {
                        return Err(ToolError::Cancelled);
                    }
                };
                let (stdin, result) = write_result
                    .map_err(|error| ToolError::Failed(format!("命令输入失败：{error}")))?;
                {
                    let mut sessions = self.sessions.lock().await;
                    if let Some(session) = sessions.get_mut(session_id)
                        && session.run_id == context.run_id
                    {
                        session.child.stdin = Some(stdin);
                    }
                }
                result.map_err(|error| ToolError::Failed(format!("命令输入失败：{error}")))?;
            }
            let deadline = Instant::now() + yield_time;
            loop {
                if context.cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let mut sessions = self.sessions.lock().await;
                let Some(session) = sessions.get_mut(session_id) else {
                    return Ok(ToolOutput::failure("命令会话不存在"));
                };
                if session.run_id != context.run_id {
                    return Ok(ToolOutput::failure("命令会话不存在"));
                }
                match session.child.try_wait() {
                    Ok(Some(status)) => {
                        let elapsed = session.started.elapsed().as_millis() as u64;
                        let sandboxed = session.sandboxed;
                        let removed = sessions.remove(session_id);
                        drop(sessions);
                        if let Some(mut finished) = removed {
                            join_capture_handles(
                                finished.stdout_handle.take(),
                                finished.stderr_handle.take(),
                            )
                            .await;
                            let stdout = take_text(&finished.stdout, output_limit);
                            let stderr = take_text(&finished.stderr, output_limit);
                            let signal = exit_signal(&status);
                            let mut output = command_output(
                                status.code(),
                                signal,
                                &stdout,
                                &stderr,
                                false,
                                false,
                                sandboxed,
                            );
                            output.details = Some(json!({
                                "exitCode": status.code(),
                                "signal": signal,
                                "timedOut": false,
                                "running": false,
                                "sandboxed": sandboxed,
                                "stdoutBytes": stdout.len(),
                                "stderrBytes": stderr.len(),
                                "elapsedMs": elapsed,
                            }));
                            return Ok(output);
                        }
                        return Ok(ToolOutput::failure("命令会话不存在"));
                    }
                    Ok(None) => {}
                    Err(_) => return Err(ToolError::Failed("命令状态未知".to_owned())),
                }
                if Instant::now() >= deadline {
                    let stdout = take_text(&session.stdout, output_limit);
                    let stderr = take_text(&session.stderr, output_limit);
                    let mut output = command_output(
                        None,
                        None,
                        &stdout,
                        &stderr,
                        false,
                        true,
                        session.sandboxed,
                    );
                    output.details = Some(json!({
                        "exitCode": null,
                        "timedOut": false,
                        "sandboxed": session.sandboxed,
                        "stdoutBytes": stdout.len(),
                        "stderrBytes": stderr.len(),
                        "running": true,
                        "sessionId": session_id,
                    }));
                    return Ok(output);
                }
                drop(sessions);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
    }
}

impl Tool for ApplyPatchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "apply_patch",
            "Apply a Codex-style whole-line patch to files inside the workspace. Use *** Begin Patch, *** Add File:, *** Update File: (with @@ hunks and optional *** Move to:), *** Delete File:, and *** End Patch. Write each file header once and put multiple @@ hunks under that same header; context lines start with a space, removals with -, additions with +. For a small inline change to an existing file, use edit instead. Example:\n*** Begin Patch\n*** Update File: src/a.rs\n@@\n-old line\n+new line\n@@\n-old second\n+new second\n*** Add File: src/b.txt\n+first line\n*** End Patch",
            json!({
                "type": "object",
                "properties": {
                    "patch": {"type": "string", "minLength": 1}
                },
                "required": ["patch"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let input = call
                .arguments
                .get("patch")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("patch".to_owned()))?;
            let patch = match patch::parse(input) {
                Ok(patch) => patch,
                Err(error) => return patch_failure_output(error),
            };
            let request =
                ExecutionRequest::new(self.workspace.clone(), self.run_id.clone(), self.scope);
            let prepared = match patch
                .prepare(self.host.as_ref(), request.clone(), context.cancel.clone())
                .await
            {
                Ok(prepared) => prepared,
                Err(error) => return patch_failure_output(error),
            };
            let views = prepared
                .as_ref()
                .map(|prepared| prepared.views.clone())
                .unwrap_or_else(|| patch.views());
            if patch_needs_approval(self.scope, context.plan_active(), self.approval_policy()) {
                let approval = ApprovalRequest::Patch(
                    PatchApproval::new(call.call_id.clone(), views.clone())
                        .with_run_id(self.run_id.clone()),
                );
                match self
                    .questions
                    .approve(approval, context.cancel.clone())
                    .await?
                {
                    ApprovalDecision::Approved => {}
                    ApprovalDecision::Denied => {
                        return Ok(ToolOutput::failure("补丁未获批准"));
                    }
                    ApprovalDecision::Abort => return Err(ToolError::Cancelled),
                }
            }
            if let Some(prepared) = prepared {
                match self
                    .host
                    .apply_managed_patch(
                        request.clone(),
                        context.clone(),
                        call.call_id.clone(),
                        prepared.edits,
                    )
                    .await
                {
                    Ok(Some(output)) => {
                        let mut details = output
                            .details
                            .clone()
                            .and_then(|details| details.as_object().cloned())
                            .unwrap_or_default();
                        details
                            .entry("files".to_owned())
                            .or_insert_with(|| json!(views));
                        return Ok(output.with_details(Value::Object(details)));
                    }
                    Ok(None) => {
                        return Err(ToolError::Failed("托管补丁不可用".to_owned()));
                    }
                    Err(error) => return Err(error),
                }
            }
            let environment = self
                .host
                .environment(request, context.cancel.clone())
                .await?;
            let files = self
                .host
                .files(self.workspace.clone(), context.cancel.clone())
                .await?;
            let sandboxed = SandboxedFiles::new(files, environment);
            if let Err(error) = patch.apply(&sandboxed).await {
                return patch_failure_output(error);
            }
            Ok(ToolOutput::text("补丁已应用").with_details(json!({"files": patch.views()})))
        })
    }
}

impl Tool for ViewImageTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "view_image",
            "Read an image file from the workspace and return it as an image block.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "minLength": 1}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(crate::contracts::ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let path = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("path".to_owned()))?;
            let request =
                ExecutionRequest::new(self.workspace.clone(), self.run_id.clone(), self.scope);
            let environment = self
                .host
                .environment(request, context.cancel.clone())
                .await?;
            let files = self
                .host
                .files(self.workspace.clone(), context.cancel.clone())
                .await?;
            let sandboxed = SandboxedFiles::new(files, environment);
            let path = PathBuf::from(path);
            let metadata = sandboxed
                .metadata(path.clone())
                .await
                .map_err(|_| ToolError::Failed("图片读取失败".to_owned()))?;
            if !metadata.is_file || metadata.size > MAX_VIEW_IMAGE_BYTES as u64 {
                return Err(ToolError::Failed("图片体积超出限制".to_owned()));
            }
            let bytes = sandboxed
                .read(path)
                .await
                .map_err(|_| ToolError::Failed("图片读取失败".to_owned()))?;
            if bytes.len() > MAX_VIEW_IMAGE_BYTES {
                return Err(ToolError::Failed("图片体积超出限制".to_owned()));
            }
            let mime_type = sniff_image_mime(&bytes)
                .ok_or_else(|| ToolError::Failed("不支持的图片格式".to_owned()))?
                .to_owned();
            Ok(ToolOutput {
                content: vec![crate::contracts::ToolContent::Image { mime_type, bytes }],
                failed: false,
                details: None,
                usage: None,
            })
        })
    }
}

impl Tool for ToolSearchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "tool_search",
            "Search the tools available in this run by name or description.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"}
                },
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(crate::contracts::ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        _context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let query = call
                .arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            let matches: Vec<Value> = self
                .tools
                .iter()
                .filter(|(name, description)| {
                    query.is_empty()
                        || name.to_ascii_lowercase().contains(&query)
                        || description.to_ascii_lowercase().contains(&query)
                })
                .map(|(name, description)| json!({"name": name, "description": description}))
                .collect();
            Ok(ToolOutput::text(
                serde_json::to_string_pretty(&matches).unwrap_or_else(|_| "[]".to_owned()),
            ))
        })
    }
}

fn update_plan_definition() -> ToolDefinition {
    ToolDefinition::new(
        "update_plan",
        "Update the visible task checklist for the current run. This does not change permissions.",
        json!({
            "type": "object",
            "properties": {
                "explanation": {"type": "string"},
                "plan": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "step": {"type": "string", "minLength": 1},
                            "status": {
                                "type": "string",
                                "enum": ["pending", "in_progress", "completed"]
                            }
                        },
                        "required": ["step", "status"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["plan"],
            "additionalProperties": false
        }),
    )
    .with_access(ToolAccess::Mutating)
    .with_execution_mode(crate::contracts::ExecutionMode::Sequential)
    .with_guideline(UPDATE_PLAN_GUIDELINE)
}

impl Tool for UpdatePlanTool {
    fn definition(&self) -> ToolDefinition {
        update_plan_definition()
    }

    fn execute(
        &self,
        call: ToolInvocation,
        _context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let checklist = parse_checklist(&call.arguments)?;
            let inner = self
                .inner
                .upgrade()
                .ok_or_else(|| ToolError::Failed("运行已结束".to_owned()))?;
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let data = serde_json::to_value(&checklist)
                .map_err(|_| ToolError::Failed("清单无效".to_owned()))?;
            inner
                .commit(&self.state, |document| {
                    document.append_custom("openflowChecklist", data.clone(), &timestamp)?;
                    Ok(())
                })
                .await?;
            self.state.publish(crate::contracts::AgentEvent::Checklist {
                checklist: checklist.clone(),
            });
            Ok(ToolOutput::text("待办清单已更新").with_details(data))
        })
    }
}

fn parse_checklist(arguments: &Value) -> Result<crate::contracts::Checklist, ToolError> {
    use crate::contracts::{Checklist, ChecklistItem, ChecklistStatus};
    let plan = arguments
        .get("plan")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::InvalidArguments("plan".to_owned()))?;
    let mut items = Vec::new();
    for item in plan {
        let step = item
            .get("step")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArguments("step".to_owned()))?;
        let status = match item.get("status").and_then(Value::as_str) {
            Some("pending") => ChecklistStatus::Pending,
            Some("in_progress") => ChecklistStatus::InProgress,
            Some("completed") => ChecklistStatus::Completed,
            _ => return Err(ToolError::InvalidArguments("status".to_owned())),
        };
        items.push(ChecklistItem::new(step, status));
    }
    Ok(Checklist {
        explanation: arguments
            .get("explanation")
            .and_then(Value::as_str)
            .map(str::to_owned),
        items,
    })
}

const COMMAND_ARGUMENT_HINT: &str =
    "cmd 必须是 shell 字符串（如 \"ls -la\"）或 argv 字符串数组（如 [\"ls\", \"-la\"]）";

fn patch_failure_output(error: patch::PatchError) -> Result<ToolOutput, ToolError> {
    let code = error.code();
    let mut details = json!({"status": "failed", "code": code});
    let message = match error {
        patch::PatchError::Host(error) => match error {
            AgentError::Cancelled => return Err(ToolError::Cancelled),
            AgentError::InvalidCommand(detail) if detail.starts_with("protected_path: ") => {
                let path = detail.trim_start_matches("protected_path: ");
                format!(
                    "补丁未应用：路径 {path} 受保护，不能通过 apply_patch 读取或修改。请选择工作区内的普通文件。"
                )
            }
            AgentError::InvalidCommand(detail) if detail == "protected_path" => {
                "补丁未应用：路径受保护，不能通过 apply_patch 读取或修改。请选择工作区内的普通文件。"
                    .to_owned()
            }
            AgentError::InvalidCommand(detail) => format!(
                "补丁路径无效：{detail}。请使用工作区内相对路径，不要使用 .. 或受保护目录。"
            ),
            other => other.code().to_owned(),
        },
        patch::PatchError::Syntax { line, detail } => {
            if let Some(line) = line {
                details["line"] = json!(line);
            }
            let location = line
                .map(|line| format!("（补丁第 {line} 行）"))
                .unwrap_or_default();
            format!(
                "补丁语法错误{location}：{detail}。请检查 *** Begin Patch、文件头、@@ hunk 和 *** End Patch 格式。"
            )
        }
        patch::PatchError::MissingFile { path } => {
            details["path"] = json!(path.clone());
            format!("补丁未应用：文件 {path} 不存在。请确认相对路径；新建文件请使用 *** Add File:。")
        }
        patch::PatchError::Decode { path } => {
            details["path"] = json!(path.clone());
            format!("补丁未应用：文件 {path} 不是有效的 UTF-8 文本，apply_patch 无法安全修改。")
        }
        patch::PatchError::Mismatch {
            path,
            hunk,
            patch_line,
        } => {
            details["path"] = json!(path.clone());
            details["hunk"] = json!(hunk);
            if let Some(patch_line) = patch_line {
                details["patchLine"] = json!(patch_line);
            }
            let location = patch_line
                .map(|line| format!("（补丁第 {line} 行）"))
                .unwrap_or_default();
            format!(
                "补丁未应用：{path} 的 hunk {hunk}{location}中的旧内容与当前文件不匹配。请重新读取 {path}，按当前内容更新该 hunk 的上下文行后重试。"
            )
        }
        patch::PatchError::Ambiguous {
            path,
            hunk,
            patch_line,
            matches,
            first_match_line,
        } => {
            details["path"] = json!(path.clone());
            details["hunk"] = json!(hunk);
            if let Some(patch_line) = patch_line {
                details["patchLine"] = json!(patch_line);
            }
            details["matches"] = json!(matches);
            details["firstMatchLine"] = json!(first_match_line);
            let location = patch_line
                .map(|line| format!("（补丁第 {line} 行）"))
                .unwrap_or_default();
            format!(
                "补丁未应用：{path} 的 hunk {hunk}{location}在文件中匹配到 {matches} 处（首个匹配从第 {first_match_line} 行开始），无法确定修改位置。请补充更多上下文行或使用带行号的 @@ 头后重试。"
            )
        }
        patch::PatchError::Path { path, detail } => {
            details["path"] = json!(path.clone());
            format!("补丁未应用：{path} {detail}。")
        }
        patch::PatchError::DuplicateFile { path, line } => {
            details["path"] = json!(path.clone());
            if let Some(line) = line {
                details["line"] = json!(line);
            }
            let location = line
                .map(|line| format!("（补丁第 {line} 行）"))
                .unwrap_or_default();
            format!(
                "补丁语法错误{location}：文件 {path} 在同一个补丁中重复出现或路径冲突。除按先 Delete File 后 Add File 的顺序替换同一路径外，同一路径只能出现一次；多个 @@ hunk 请放在同一文件头下后重试。"
            )
        }
    };
    Ok(ToolOutput::failure(message).with_details(details))
}

fn looks_like_json_argv(command: &str) -> bool {
    let trimmed = command.trim();
    if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        return false;
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(items)) => items.iter().any(|item| item.is_string() || item.is_array()),
        _ => false,
    }
}

fn command_argv(arguments: &Value) -> Result<Vec<String>, String> {
    let Some(cmd) = arguments.get("cmd") else {
        if arguments.get("command").is_some() {
            return Err(format!(
                "缺少参数 cmd（不支持 command）；{COMMAND_ARGUMENT_HINT}"
            ));
        }
        return Err(format!("缺少参数 cmd；{COMMAND_ARGUMENT_HINT}"));
    };
    match cmd {
        Value::String(command) => {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                return Err(format!("cmd 不能为空；{COMMAND_ARGUMENT_HINT}"));
            }
            if looks_like_json_argv(trimmed) {
                return Err(
                    "cmd 是 JSON 数组字符串，不会按 shell 命令或 argv 静默解释执行。请直接传 argv 字符串数组（如 [\"ls\", \"-la\"]），或传普通 shell 字符串（如 \"ls -la\"）".to_owned(),
                );
            }
            Ok(vec!["/bin/sh".to_owned(), "-c".to_owned(), command.clone()])
        }
        Value::Array(values) => {
            if values.is_empty() {
                return Err(format!("cmd 不能为空数组；{COMMAND_ARGUMENT_HINT}"));
            }
            let mut argv = Vec::with_capacity(values.len());
            for (index, value) in values.iter().enumerate() {
                let Some(argument) = value.as_str() else {
                    let reason = if value.is_array() {
                        "数组元素不能是嵌套数组"
                    } else {
                        "每个元素都必须是字符串"
                    };
                    return Err(format!(
                        "cmd[{index}] 无效：{reason}；{COMMAND_ARGUMENT_HINT}"
                    ));
                };
                if index == 0 && argument.trim().is_empty() {
                    return Err(format!("cmd[0] 不能为空；{COMMAND_ARGUMENT_HINT}"));
                }
                if index == 0 && looks_like_json_argv(argument) {
                    return Err(
                        "cmd[0] 是 JSON 数组字符串，不会按 argv 静默解释执行。请直接传 argv 字符串数组（如 [\"ls\", \"-la\"]），或传普通 shell 字符串（如 \"ls -la\"）".to_owned(),
                    );
                }
                argv.push(argument.to_owned());
            }
            Ok(argv)
        }
        _ => Err(format!("cmd 类型无效；{COMMAND_ARGUMENT_HINT}")),
    }
}

fn workdir(arguments: &Value, root: &Path) -> Result<PathBuf, ToolError> {
    let path = arguments
        .get("workdir")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf());
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    let path = crate::execution::normalize(&path)
        .map_err(|_| ToolError::InvalidArguments("workdir".to_owned()))?;
    let canonical_root = std::fs::canonicalize(root)
        .map_err(|_| ToolError::InvalidArguments("workdir".to_owned()))?;
    let canonical_path = std::fs::canonicalize(&path)
        .map_err(|_| ToolError::InvalidArguments("workdir".to_owned()))?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(ToolError::InvalidArguments("workdir".to_owned()));
    }
    Ok(canonical_path)
}

fn effective_approval_policy(
    scope: ToolScope,
    plan_active: bool,
    policy: AgentApprovalPolicy,
) -> AgentApprovalPolicy {
    if scope == ToolScope::Scheduled || plan_active {
        AgentApprovalPolicy::AskForApproval
    } else {
        policy
    }
}

fn resolve_unsandboxed(
    scope: ToolScope,
    plan_active: bool,
    requested_unsandboxed: bool,
    policy: AgentApprovalPolicy,
) -> Option<bool> {
    if scope == ToolScope::Scheduled || plan_active {
        if requested_unsandboxed {
            return None;
        }
        return Some(false);
    }
    Some(requested_unsandboxed || policy == AgentApprovalPolicy::FullAccess)
}

fn command_needs_approval(
    scope: ToolScope,
    unsandboxed: bool,
    plan_active: bool,
    argv: &[String],
    policy: AgentApprovalPolicy,
) -> bool {
    if scope == ToolScope::Scheduled {
        return false;
    }
    let effective = effective_approval_policy(scope, plan_active, policy);
    let auto_approved = match effective {
        AgentApprovalPolicy::AskForApproval => false,
        AgentApprovalPolicy::ApproveForMe => !unsandboxed,
        AgentApprovalPolicy::FullAccess => true,
    };
    !auto_approved && (unsandboxed || plan_active || !known_safe(argv))
}

fn patch_needs_approval(scope: ToolScope, plan_active: bool, policy: AgentApprovalPolicy) -> bool {
    let effective = effective_approval_policy(scope, plan_active, policy);
    scope != ToolScope::Scheduled && effective != AgentApprovalPolicy::FullAccess
}

pub(crate) enum PluginToolApprovalOutcome {
    Execute,
    Ask,
    ForegroundRequired,
}

pub(crate) fn plugin_tool_approval(
    access: ToolAccess,
    policy: AgentApprovalPolicy,
    scope: ToolScope,
) -> PluginToolApprovalOutcome {
    if access == ToolAccess::ReadOnly || policy == AgentApprovalPolicy::FullAccess {
        return PluginToolApprovalOutcome::Execute;
    }
    if scope == ToolScope::Scheduled {
        return PluginToolApprovalOutcome::ForegroundRequired;
    }
    PluginToolApprovalOutcome::Ask
}

fn known_safe(argv: &[String]) -> bool {
    let argv = if argv.len() == 3 && argv[0] == "/bin/sh" && argv[1] == "-c" {
        let command = &argv[2];
        if command.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '|' | '&'
                        | ';'
                        | '<'
                        | '>'
                        | '('
                        | ')'
                        | '$'
                        | '`'
                        | '\n'
                        | '\r'
                        | '\''
                        | '"'
                        | '\\'
                        | '#'
                        | '*'
                        | '?'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                )
        }) {
            return false;
        }
        command
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    } else {
        argv.to_vec()
    };
    let Some(program) = argv.first().and_then(|value| allowed_program_name(value)) else {
        return false;
    };
    match program {
        "ls" | "cat" | "head" | "tail" | "wc" | "pwd" | "echo" | "which" | "stat" | "file"
        | "grep" | "diff" => true,
        "rg" => safe_rg_args(&argv[1..]),
        "git" => match argv.get(1).map(String::as_str) {
            Some("status") => safe_git_readonly_args(&argv[2..]),
            Some("log") => {
                safe_git_readonly_args(&argv[2..]) && safe_git_diff_drivers(&argv[2..], false)
            }
            Some("show") => {
                safe_git_readonly_args(&argv[2..]) && safe_git_diff_drivers(&argv[2..], true)
            }
            Some("diff") => {
                safe_git_diff_args(&argv[2..]) && safe_git_diff_drivers(&argv[2..], true)
            }
            _ => false,
        },
        _ => false,
    }
}

fn safe_rg_args(args: &[String]) -> bool {
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            return true;
        }
        if !arg.starts_with('-') || arg == "-" {
            index += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (flag, has_value) = match long.split_once('=') {
                Some((name, _)) => (name, true),
                None => (long, false),
            };
            match flag {
                "ignore-case"
                | "case-sensitive"
                | "smart-case"
                | "line-number"
                | "no-line-number"
                | "with-filename"
                | "no-filename"
                | "files-with-matches"
                | "files-without-match"
                | "count"
                | "count-matches"
                | "invert-match"
                | "word-regexp"
                | "line-regexp"
                | "fixed-strings"
                | "only-matching"
                | "quiet"
                | "hidden"
                | "no-ignore"
                | "files"
                | "heading"
                | "no-heading"
                | "vimgrep"
                | "json"
                | "stats"
                | "multiline"
                | "follow"
                | "text"
                | "null"
                | "no-messages"
                | "column"
                | "no-column" => {
                    if has_value {
                        return false;
                    }
                    index += 1;
                }
                "after-context" | "before-context" | "context" | "max-count" | "glob" | "iglob"
                | "type" | "type-not" | "regexp" | "file" | "max-depth" | "max-columns"
                | "color" | "sort" | "sortr" | "threads" => {
                    index += if has_value { 1 } else { 2 };
                }
                _ => return false,
            }
            continue;
        }
        let short = &arg[1..];
        let mut chars = short.chars().peekable();
        let mut consumes_next = false;
        while let Some(ch) = chars.next() {
            match ch {
                'i' | 's' | 'S' | 'n' | 'N' | 'H' | 'I' | 'l' | 'c' | 'v' | 'w' | 'x' | 'F'
                | 'o' | 'q' | 'u' | 'a' | 'L' | 'p' | 'z' | '0' | 'U' => {}
                'A' | 'B' | 'C' | 'm' | 'g' | 't' | 'T' | 'e' | 'f' | 'd' | 'M' | 'j' => {
                    if chars.peek().is_none() {
                        consumes_next = true;
                    }
                    break;
                }
                _ => return false,
            }
        }
        index += if consumes_next { 2 } else { 1 };
    }
    true
}

fn safe_git_readonly_args(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            return true;
        }
        if !arg.starts_with('-') {
            continue;
        }
        let flag = arg.split_once('=').map_or(arg.as_str(), |(name, _)| name);
        if matches!(
            flag,
            "--output"
                | "--ext-diff"
                | "--textconv"
                | "--exec"
                | "--exec-path"
                | "-c"
                | "--upload-pack"
                | "--no-index"
                | "--paginate"
        ) {
            return false;
        }
    }
    true
}

fn safe_git_diff_args(args: &[String]) -> bool {
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            return true;
        }
        if !arg.starts_with('-') || arg == "-" {
            index += 1;
            continue;
        }
        let (flag, has_value) = match arg.split_once('=') {
            Some((name, _)) => (name, true),
            None => (arg, false),
        };
        match flag {
            "--stat"
            | "--numstat"
            | "--shortstat"
            | "--summary"
            | "--name-only"
            | "--name-status"
            | "--cached"
            | "--staged"
            | "--patch"
            | "-p"
            | "-u"
            | "--no-patch"
            | "-s"
            | "--raw"
            | "--check"
            | "--compact-summary"
            | "--no-color"
            | "--ignore-space-change"
            | "-b"
            | "--ignore-all-space"
            | "-w"
            | "--ignore-blank-lines"
            | "--ignore-cr-at-eol"
            | "--no-ext-diff"
            | "--no-textconv"
            | "--no-renames"
            | "--relative"
            | "--full-index"
            | "--binary"
            | "--histogram"
            | "--patience"
            | "--minimal"
            | "--pickaxe-regex"
            | "--no-prefix"
            | "--ita-invisible-in-index"
            | "--base"
            | "--ours"
            | "--theirs"
            | "-0"
            | "-1"
            | "-2"
            | "-3" => {
                if has_value {
                    return false;
                }
                index += 1;
            }
            "--color"
            | "--word-diff"
            | "--unified"
            | "--diff-filter"
            | "--find-renames"
            | "--find-copies"
            | "--abbrev"
            | "--src-prefix"
            | "--dst-prefix"
            | "--inter-hunk-context"
            | "--function-context"
            | "-W"
            | "-U"
            | "-M"
            | "-C" => {
                index += 1;
            }
            "-S" | "-G" => {
                index += if has_value { 1 } else { 2 };
            }
            _ if arg.starts_with("-U")
                || arg.starts_with("-S")
                || arg.starts_with("-G")
                || arg.starts_with("-M")
                || arg.starts_with("-C") =>
            {
                index += 1;
            }
            _ => return false,
        }
    }
    true
}

fn safe_git_diff_drivers(args: &[String], default_patch: bool) -> bool {
    let mut emits_patch = default_patch;
    let mut no_ext_diff = false;
    let mut no_textconv = false;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            break;
        }
        let flag = arg.split_once('=').map_or(arg, |(name, _)| name);
        match flag {
            "--no-ext-diff" => no_ext_diff = true,
            "--no-textconv" => no_textconv = true,
            "-s" | "--no-patch" => emits_patch = false,
            "-p" | "--patch" | "-u" | "--stat" | "--numstat" | "--shortstat" | "--summary"
            | "--name-only" | "--name-status" | "--raw" | "--word-diff" | "--dirstat"
            | "--color-words" => emits_patch = true,
            _ => {}
        }
        index += if git_flag_takes_value(arg) { 2 } else { 1 };
    }
    !emits_patch || (no_ext_diff && no_textconv)
}

fn git_flag_takes_value(arg: &str) -> bool {
    if arg.starts_with("--") {
        let flag = arg.split_once('=').map_or(arg, |(name, _)| name);
        return !arg.contains('=')
            && matches!(
                flag,
                "--anchored"
                    | "--decorate-refs"
                    | "--decorate-refs-exclude"
                    | "--diff-filter"
                    | "--src-prefix"
                    | "--dst-prefix"
                    | "--encoding"
                    | "--exclude"
                    | "--ignore-matching-lines"
                    | "--inter-hunk-context"
                    | "--line-prefix"
                    | "--date"
                    | "--max-count"
                    | "--rotate-to"
                    | "--skip"
                    | "--skip-to"
                    | "--since"
                    | "--after"
                    | "--until"
                    | "--before"
                    | "--author"
                    | "--committer"
                    | "--grep"
                    | "--glob"
                    | "--word-diff-regex"
            );
    }
    matches!(arg, "-n" | "-S" | "-G" | "-I" | "-L")
}

fn allowed_program_name(value: &str) -> Option<&str> {
    if value.is_empty() {
        return None;
    }
    if let Some(name) = value
        .strip_prefix("/usr/bin/")
        .or_else(|| value.strip_prefix("/bin/"))
    {
        return (!name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
            && name != "."
            && name != "..")
            .then_some(name);
    }
    let mut components = Path::new(value).components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(_)), None)
            if !value.contains('/') && !value.contains('\\') =>
        {
            Some(value)
        }
        _ => None,
    }
}

fn capture<T: std::io::Read + Send + 'static>(
    stream: Option<T>,
    buffer: Arc<Mutex<BoundedOutput>>,
) -> Result<Option<std::thread::JoinHandle<()>>, ToolError> {
    let Some(mut stream) = stream else {
        return Ok(None);
    };
    let handle = std::thread::Builder::new()
        .spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(size) => {
                        let mut output = buffer
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        output.push(&chunk[..size]);
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|_| ToolError::Failed("命令输出捕获失败".to_owned()))?;
    Ok(Some(handle))
}

async fn join_capture_handles(
    stdout_handle: Option<std::thread::JoinHandle<()>>,
    stderr_handle: Option<std::thread::JoinHandle<()>>,
) {
    let deadline = Instant::now() + Duration::from_millis(200);
    for handle in [stdout_handle, stderr_handle].into_iter().flatten() {
        while !handle.is_finished() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if handle.is_finished() {
            match handle.join() {
                Ok(()) | Err(_) => {}
            }
        }
    }
}

fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _unused = status;
        None
    }
}

fn take_text(buffer: &Arc<Mutex<BoundedOutput>>, limit: usize) -> String {
    let mut output = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    output.take_text(limit)
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let head: String = text.chars().take(limit / 2).collect();
    let tail: String = text
        .chars()
        .rev()
        .take(limit / 2)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("{head}\n\n[输出已截断]\n\n{tail}")
}

fn command_output(
    exit_code: Option<i32>,
    signal: Option<i32>,
    stdout: &str,
    stderr: &str,
    timed_out: bool,
    running: bool,
    sandboxed: bool,
) -> ToolOutput {
    let mut text = String::new();
    if let Some(code) = exit_code {
        text.push_str(&format!("exit_code: {code}\n"));
    } else if let Some(signal) = signal {
        text.push_str(&format!("exit_code: signal {signal}\n"));
    } else if timed_out {
        text.push_str("exit_code: timeout\n");
    } else if running {
        text.push_str("exit_code: running\n");
    } else {
        text.push_str("exit_code: terminated\n");
    }
    text.push_str(&format!("sandboxed: {sandboxed}\n"));
    if !stdout.is_empty() {
        text.push_str("stdout:\n");
        text.push_str(stdout);
    }
    if !stderr.is_empty() {
        text.push_str("stderr:\n");
        text.push_str(stderr);
    }
    let failed =
        exit_code.is_some_and(|code| code != 0) || timed_out || (!running && exit_code.is_none());
    ToolOutput {
        content: vec![crate::contracts::ToolContent::Text(text)],
        failed,
        details: Some(json!({
            "exitCode": exit_code,
            "signal": signal,
            "timedOut": timed_out,
            "running": running,
            "sandboxed": sandboxed,
            "stdoutBytes": stdout.len(),
            "stderrBytes": stderr.len(),
        })),
        usage: None,
    }
}

fn terminate(child: &mut Child) {
    let process_id = child.id();
    if let Err(error) = Command::new("/bin/kill")
        .arg("-KILL")
        .arg(format!("-{process_id}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        logging::debug!(error = %error, "agent.command_cleanup_failed");
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                logging::debug!("agent.command_wait_timed_out");
                break;
            }
            Err(error) => {
                logging::debug!(error = %error, "agent.command_wait_failed");
                break;
            }
        }
    }
}

const MAX_VIEW_IMAGE_BYTES: usize = 10 * 1024 * 1024;

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl CommandApproval {
    fn with_optional_reason(mut self, reason: Option<String>) -> Self {
        self.reason = reason;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::contracts::{
        AgentApprovalPolicy, AgentError, ChecklistStatus, ExecutionMode, ToolAccess,
    };
    use crate::runtime::{SandboxedCommandAutoApprove, SessionKey};

    struct DefinitionOnlyTool {
        definition: ToolDefinition,
    }

    impl Tool for DefinitionOnlyTool {
        fn definition(&self) -> ToolDefinition {
            self.definition.clone()
        }

        fn execute(
            &self,
            _call: ToolInvocation,
            _context: ToolContext,
        ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
            Box::pin(async { Err(ToolError::Failed("unused".to_owned())) })
        }
    }

    #[test]
    fn command_strings_and_argv_arrays_are_distinct() {
        let argv = command_argv(&json!({"cmd": "printf hi"})).expect("shell argv");
        assert_eq!(argv, vec!["/bin/sh", "-c", "printf hi"]);
        let argv = command_argv(&json!({"cmd": ["printf", "hi"]})).expect("direct argv");
        assert_eq!(argv, vec!["printf", "hi"]);
        let error = command_argv(&json!({"cmd": ["ls", 1]})).expect_err("non-string element");
        assert!(
            error
                .to_string()
                .contains("cmd[1] 无效：每个元素都必须是字符串")
        );
    }

    #[test]
    fn command_misuse_is_rejected_before_execution() {
        let error = command_argv(&json!({"cmd": [["ls", "-la"]]})).expect_err("nested");
        assert!(
            error
                .to_string()
                .contains("cmd[0] 无效：数组元素不能是嵌套数组")
        );
        let error = command_argv(&json!({"cmd": "[\"ls\", \"-la\"]"})).expect_err("json string");
        assert!(
            error
                .to_string()
                .contains("cmd 是 JSON 数组字符串，不会按 shell 命令或 argv 静默解释执行")
        );
        let error =
            command_argv(&json!({"cmd": ["[\"ls\", \"-la\"]"]})).expect_err("json argv element");
        assert!(
            error
                .to_string()
                .contains("cmd[0] 是 JSON 数组字符串，不会按 argv 静默解释执行")
        );
        let error = command_argv(&json!({"command": "ls -la"})).expect_err("wrong key");
        assert!(error.to_string().contains("缺少参数 cmd（不支持 command）"));
        let error = command_argv(&json!({})).expect_err("missing");
        assert!(error.to_string().contains("缺少参数 cmd"));
        let error = command_argv(&json!({"cmd": "  "})).expect_err("empty string");
        assert!(error.to_string().contains("cmd 不能为空"));
        let error = command_argv(&json!({"cmd": []})).expect_err("empty array");
        assert!(error.to_string().contains("cmd 不能为空数组"));
    }

    #[test]
    fn exec_command_schema_rejects_misuse_before_execution() {
        let tool = ExecCommandTool::new(
            Arc::new(ManagedPatchHost {
                applied: Arc::new(Mutex::new(Vec::new())),
                snapshots: HashMap::new(),
            }),
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
            Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        );
        let definition = tool.definition();
        assert!(definition.description.contains("[\"ls\", \"-la\"]"));
        assert!(definition.description.contains("ls -la"));
        let error = crate::runtime::validate_tool_arguments(
            &tool,
            &definition.parameters,
            &json!({"command": "secret-token-xyz"}),
        )
        .expect_err("wrong key");
        assert!(error.contains("缺少参数 cmd（不支持 command）"));
        assert!(error.contains("cmd 必须是 shell 字符串"));
        assert!(error.contains("[\"ls\", \"-la\"]"));
        assert!(error.contains("ls -la"));
        assert!(!error.contains("secret-token-xyz"));
        let error = crate::runtime::validate_tool_arguments(
            &tool,
            &definition.parameters,
            &json!({"cmd": [["secret-token-xyz"]]}),
        )
        .expect_err("nested argv");
        assert!(error.contains("cmd[0] 无效：数组元素不能是嵌套数组"));
        assert!(error.contains("[\"ls\", \"-la\"]"));
        assert!(!error.contains("secret-token-xyz"));
        let error =
            crate::runtime::validate_tool_arguments(&tool, &definition.parameters, &json!({}))
                .expect_err("missing cmd");
        assert!(error.contains("缺少参数 cmd"));
        assert!(error.contains("ls -la"));
        assert!(
            crate::runtime::validate_tool_arguments(
                &tool,
                &definition.parameters,
                &json!({"cmd": "ls -la"})
            )
            .is_ok()
        );
        assert!(
            crate::runtime::validate_tool_arguments(
                &tool,
                &definition.parameters,
                &json!({"cmd": ["ls", "-la"]})
            )
            .is_ok()
        );
    }

    #[test]
    fn update_plan_guideline_is_english_and_optional() {
        let definition = update_plan_definition();
        assert_eq!(definition.name, "update_plan");
        assert_eq!(
            definition.prompt_guidelines,
            vec![UPDATE_PLAN_GUIDELINE.to_owned()]
        );
        assert!(UPDATE_PLAN_GUIDELINE.contains("update_plan"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("complex multi-stage work"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("Skip it by default"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("one step in progress"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("avoid per-call updates"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("optional"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("no plan approval"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("grants no permissions"));
        assert!(UPDATE_PLAN_GUIDELINE.contains("never bypasses approvals"));
        assert!(UPDATE_PLAN_GUIDELINE.is_ascii());
    }

    #[tokio::test]
    async fn update_plan_guideline_reaches_default_prompt_assembly() {
        let tool = Arc::new(DefinitionOnlyTool {
            definition: update_plan_definition(),
        }) as Arc<dyn Tool>;
        let prompt = crate::test_support::build_system_prompt(
            &crate::contracts::PromptResources::default(),
            crate::contracts::HostEnvironment {
                platform: "test".to_owned(),
                time_zone: "UTC".to_owned(),
                system_prompt: None,
            },
            0,
            false,
            &[tool],
            false,
            false,
            None,
        )
        .await
        .expect("prompt");
        assert!(prompt.contains(UPDATE_PLAN_GUIDELINE));
        assert!(prompt.contains("update_plan"));
    }

    #[test]
    fn apply_patch_description_shows_compact_multi_file_and_multi_hunk_example() {
        let definition = ApplyPatchTool::new(
            Arc::new(LegacyPatchHost {
                root: PathBuf::new(),
                files: Arc::new(MemoryFiles::default()),
            }),
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        )
        .definition();
        assert!(definition.description.contains(
            "*** Update File: src/a.rs\n@@\n-old line\n+new line\n@@\n-old second\n+new second\n*** Add File: src/b.txt\n+first line\n*** End Patch"
        ));
        assert!(definition.description.contains("use edit instead"));
    }

    #[tokio::test]
    async fn run_cleanup_removes_its_command_sessions() {
        let sessions = command_sessions();
        #[cfg(unix)]
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 5")
            .process_group(0)
            .spawn()
            .expect("child");
        #[cfg(not(unix))]
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 5")
            .spawn()
            .expect("child");
        sessions.lock().await.insert(
            "call".to_owned(),
            CommandSession {
                child,
                stdout: Arc::new(Mutex::new(BoundedOutput::default())),
                stderr: Arc::new(Mutex::new(BoundedOutput::default())),
                stdout_handle: None,
                stderr_handle: None,
                started: Instant::now(),
                run_id: types::RunId::new(),
                sandboxed: true,
            },
        );
        kill_sessions_for_run(&sessions, &types::RunId::new()).await;
        assert_eq!(sessions.lock().await.len(), 1);
        let run_id = sessions
            .lock()
            .await
            .values()
            .next()
            .map(|session| session.run_id.clone())
            .expect("session");
        kill_sessions_for_run(&sessions, &run_id).await;
        assert!(sessions.lock().await.is_empty());
    }

    #[test]
    fn workdir_cannot_escape_the_root() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join("inside")).expect("inside dir");
        assert!(workdir(&json!({"workdir": "../outside"}), root.path()).is_err());
        assert!(workdir(&json!({"workdir": "inside"}), root.path()).is_ok());
    }

    #[test]
    fn bounded_output_caps_memory_and_preserves_head_and_tail() {
        let mut output = BoundedOutput::default();
        output.push(&vec![b'A'; MAX_CAPTURE_HEAD_BYTES]);
        output.push(&vec![b'M'; MAX_CAPTURE_TAIL_BYTES * 2]);
        output.push(b"TAIL_MARKER");
        let text = output.take_text(200);
        assert!(text.starts_with("AAAA"));
        assert!(text.contains("[输出已截断]"));
        assert!(text.ends_with("TAIL_MARKER"));
    }

    #[test]
    fn known_safe_rejects_unsafe_git_flags() {
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--output=/tmp/out".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "status".to_owned(),
            "-c".to_owned(),
            "core.pager=sh".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--ext-diff".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "show".to_owned(),
            "--exec-path=/tmp".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "ls\nbreak".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "ls back\\slash".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "rg \"--pre=sh\" needle".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "git diff '--output=/tmp/out' --no-ext-diff --no-textconv".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "show".to_owned(),
            "--".to_owned(),
            "--no-patch".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "rg *".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "rg {--pre=sh,needle}".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--color".to_owned(),
            "-p".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--function-context".to_owned(),
            "-p".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "-M".to_owned(),
            "-p".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "-SfooM".to_owned(),
            "-p".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--diff-filter".to_owned(),
            "--no-textconv".to_owned(),
            "-p".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--date".to_owned(),
            "--no-textconv".to_owned(),
            "-p".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
        for flag in [
            "--anchored",
            "--decorate-refs",
            "--decorate-refs-exclude",
            "--encoding",
            "--exclude",
            "--ignore-matching-lines",
            "--line-prefix",
            "--rotate-to",
            "--skip-to",
            "--word-diff-regex",
        ] {
            assert!(
                !known_safe(&[
                    "git".to_owned(),
                    "log".to_owned(),
                    flag.to_owned(),
                    "--no-textconv".to_owned(),
                    "-p".to_owned(),
                    "--no-ext-diff".to_owned()
                ]),
                "{flag}"
            );
        }
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "-I".to_owned(),
            "--no-textconv".to_owned(),
            "-p".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned(),
            "-W".to_owned(),
            "--output=/tmp/x".to_owned()
        ]));
    }

    #[test]
    fn known_safe_commands_skip_approval() {
        assert!(known_safe(&["ls".to_owned(), "-la".to_owned()]));
        assert!(known_safe(&[
            "git".to_owned(),
            "status".to_owned(),
            "--short".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "ls | wc -l".to_owned()
        ]));
        assert!(!known_safe(&[
            "sed".to_owned(),
            "-i".to_owned(),
            "s/a/b/".to_owned(),
            "file".to_owned()
        ]));
        assert!(!known_safe(&[
            "find".to_owned(),
            ".".to_owned(),
            "-delete".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "ls\ncat /etc/passwd".to_owned()
        ]));
        assert!(!known_safe(&[
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "ls\rwhoami".to_owned()
        ]));
        assert!(!known_safe(&[
            "rg".to_owned(),
            "--pre".to_owned(),
            "./hook".to_owned(),
            "needle".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--output=outside".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--ext-diff".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "status".to_owned(),
            "--output=outside".to_owned()
        ]));
        assert!(known_safe(&[
            "rg".to_owned(),
            "-n".to_owned(),
            "needle".to_owned(),
            "src".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--stat".to_owned()
        ]));
        assert!(known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned(),
            "--stat".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "-p".to_owned()
        ]));
        assert!(known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--oneline".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "show".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
        assert!(known_safe(&[
            "git".to_owned(),
            "show".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned()
        ]));
        assert!(known_safe(&[
            "git".to_owned(),
            "show".to_owned(),
            "--no-patch".to_owned()
        ]));
        for command in [
            "rg '--pre=sh' foo",
            "git diff '--output=/tmp/x'",
            r"rg \--pre=sh",
            "git log -p --no-ext-diff # --no-textconv",
        ] {
            assert!(
                !known_safe(&["/bin/sh".to_owned(), "-c".to_owned(), command.to_owned()]),
                "{command}"
            );
        }
        assert!(!known_safe(&[
            "git".to_owned(),
            "diff".to_owned(),
            "--".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "-S".to_owned(),
            "--no-textconv".to_owned(),
            "-p".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
        assert!(!known_safe(&[
            "git".to_owned(),
            "log".to_owned(),
            "--grep".to_owned(),
            "--no-textconv".to_owned(),
            "-p".to_owned(),
            "--no-ext-diff".to_owned()
        ]));
    }

    #[test]
    fn checklist_statuses_are_parsed() {
        let checklist = parse_checklist(&json!({
            "explanation": "working",
            "plan": [
                {"step": "read", "status": "completed"},
                {"step": "write", "status": "in_progress"},
                {"step": "verify", "status": "pending"}
            ]
        }))
        .expect("checklist");
        assert_eq!(checklist.explanation.as_deref(), Some("working"));
        assert_eq!(checklist.items.len(), 3);
        assert_eq!(checklist.items[0].status, ChecklistStatus::Completed);
        assert_eq!(checklist.items[1].status, ChecklistStatus::InProgress);
        assert_eq!(checklist.items[2].status, ChecklistStatus::Pending);
    }

    #[test]
    fn exec_command_guidelines_keep_scratch_files_out_of_the_workspace() {
        let tool = ExecCommandTool::new(
            Arc::new(UnusedHost),
            Arc::new(DeniedQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
            command_sessions(),
        );
        let definition = tool.definition();
        assert!(definition.description.contains("$TMPDIR"));
        let guideline = definition
            .prompt_guidelines
            .iter()
            .find(|guideline| guideline.contains("$TMPDIR"))
            .expect("tmpdir guideline");
        assert!(guideline.contains("stdin"));
        assert!(guideline.contains("project directory"));
        assert!(guideline.contains("remove"));
    }

    #[test]
    fn exec_and_patch_are_sequential_and_mutating() {
        let host = Arc::new(UnusedHost);
        let patch = ApplyPatchTool::new(
            host.clone(),
            Arc::new(DeniedQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        let definition = patch.definition();
        assert_eq!(definition.name, "apply_patch");
        assert_eq!(definition.access, ToolAccess::Mutating);
        assert_eq!(definition.execution_mode, ExecutionMode::Sequential);
    }

    #[cfg(target_os = "macos")]
    struct TestHost {
        environment: crate::contracts::ExecutionEnvironment,
    }

    #[cfg(target_os = "macos")]
    impl ExecutionHost for TestHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ExecutionEnvironment, AgentError>> {
            let environment = self.environment.clone();
            Box::pin(async move { Ok(environment) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn crate::contracts::WorkspaceFiles>, AgentError>> {
            Box::pin(async { Err(AgentError::SessionNotFound) })
        }
    }

    struct TestQuestions {
        decision: crate::contracts::ApprovalDecision,
        requests: AtomicUsize,
    }

    impl crate::contracts::QuestionSink for TestQuestions {
        fn ask(
            &self,
            _request: crate::contracts::QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<crate::contracts::QuestionAnswer, AgentError>> {
            Box::pin(async { Ok(crate::contracts::QuestionAnswer::default()) })
        }

        fn approve<'a>(
            &'a self,
            _request: ApprovalRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ApprovalDecision, AgentError>> {
            self.requests.fetch_add(1, Ordering::SeqCst);
            let decision = self.decision;
            Box::pin(async move { Ok(decision) })
        }
    }

    fn test_context(questions: Arc<dyn crate::contracts::QuestionSink>) -> ToolContext {
        test_context_for_run(questions, types::RunId::new())
    }

    fn test_context_for_run(
        questions: Arc<dyn crate::contracts::QuestionSink>,
        run_id: types::RunId,
    ) -> ToolContext {
        ToolContext::new(
            run_id,
            crate::contracts::SessionHandle::new(
                crate::contracts::WorkspaceId::new(),
                crate::contracts::SessionFile::new(),
                types::SessionId::parse("test-session").expect("session id"),
            ),
            types::CancellationToken::new(),
            questions,
        )
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn exec_command_runs_inside_the_sandbox() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let tool = ExecCommandTool::new(
            host,
            questions.clone(),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
            command_sessions(),
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "printf hi"}),
                },
                test_context(questions.clone()),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert!(output.text_content().contains("hi"));
        assert_eq!(questions.requests.load(Ordering::SeqCst), 1);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn exec_command_returns_partial_output_with_running_session() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let run_id = types::RunId::new();
        let sessions = command_sessions();
        let tool = ExecCommandTool::new(
            host,
            questions.clone(),
            crate::contracts::WorkspaceId::new(),
            run_id.clone(),
            ToolScope::Main,
            sessions.clone(),
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({
                        "cmd": "printf early; sleep 2; printf late",
                        "yield_time_ms": 800
                    }),
                },
                test_context_for_run(questions.clone(), run_id.clone()),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert!(output.text_content().contains("early"));
        let details = output.details.expect("details");
        assert_eq!(details["running"], true);
        let session_id = details["sessionId"]
            .as_str()
            .expect("session id")
            .to_owned();
        let stdin = WriteStdinTool::new(sessions.clone());
        let completed = stdin
            .execute(
                ToolInvocation {
                    call_id: "stdin".to_owned(),
                    name: "write_stdin".to_owned(),
                    arguments: json!({"session_id": session_id, "chars": "", "yield_time_ms": 4000}),
                },
                test_context_for_run(questions, run_id.clone()),
            )
            .await
            .expect("stdin");
        assert!(completed.text_content().contains("late"));
        kill_sessions_for_run(&sessions, &run_id).await;
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn write_stdin_sends_pending_input_only_once() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let run_id = types::RunId::new();
        let sessions = command_sessions();
        let exec = ExecCommandTool::new(
            host,
            questions.clone(),
            crate::contracts::WorkspaceId::new(),
            run_id.clone(),
            ToolScope::Main,
            sessions.clone(),
        );
        let started = exec
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "cat", "yield_time_ms": 100}),
                },
                test_context_for_run(questions.clone(), run_id.clone()),
            )
            .await
            .expect("execute");
        let session_id = started.details.expect("details")["sessionId"]
            .as_str()
            .expect("session id")
            .to_owned();
        let stdin = WriteStdinTool::new(sessions.clone());
        let first = stdin
            .execute(
                ToolInvocation {
                    call_id: "stdin-1".to_owned(),
                    name: "write_stdin".to_owned(),
                    arguments: json!({
                        "session_id": session_id,
                        "chars": "first\n",
                        "yield_time_ms": 600
                    }),
                },
                test_context_for_run(questions.clone(), run_id.clone()),
            )
            .await
            .expect("first");
        assert_eq!(first.text_content().matches("first").count(), 1);
        let second = stdin
            .execute(
                ToolInvocation {
                    call_id: "stdin-2".to_owned(),
                    name: "write_stdin".to_owned(),
                    arguments: json!({
                        "session_id": session_id,
                        "chars": "second\n",
                        "yield_time_ms": 600
                    }),
                },
                test_context_for_run(questions, run_id.clone()),
            )
            .await
            .expect("second");
        assert_eq!(second.text_content().matches("second").count(), 1);
        assert!(!second.text_content().contains("first"));
        kill_sessions_for_run(&sessions, &run_id).await;
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn denied_command_returns_a_failed_tool_result() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Denied,
            requests: AtomicUsize::new(0),
        });
        let tool = ExecCommandTool::new(
            host,
            questions.clone(),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
            command_sessions(),
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "printf hi"}),
                },
                test_context(questions.clone()),
            )
            .await
            .expect("execute");
        assert!(output.failed);
        assert_eq!(questions.requests.load(Ordering::SeqCst), 1);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn scheduled_command_never_asks_for_approval() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Denied,
            requests: AtomicUsize::new(0),
        });
        let tool = ExecCommandTool::new(
            host,
            questions.clone(),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Scheduled,
            command_sessions(),
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "printf hi"}),
                },
                test_context(questions.clone()),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert_eq!(questions.requests.load(Ordering::SeqCst), 0);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn allow_all_sandboxed_runs_the_next_command_without_asking() {
        let root = tempfile::tempdir().expect("tempdir");
        let host = Arc::new(TestHost {
            environment: crate::contracts::ExecutionEnvironment::new(
                root.path().to_path_buf(),
                Vec::new(),
                root.path().to_path_buf(),
            ),
        });
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let policy = SandboxedCommandAutoApprove::default();
        let workspace = crate::contracts::WorkspaceId::new();
        let session = test_session_key(&workspace, "allowed.jsonl");
        policy.set_policy(session.clone(), AgentApprovalPolicy::ApproveForMe);
        let tool = ExecCommandTool::new(
            host,
            questions.clone(),
            workspace.clone(),
            types::RunId::new(),
            ToolScope::Main,
            command_sessions(),
        )
        .with_approval_policies(policy.clone(), session.clone());
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "printf hi"}),
                },
                test_context(questions.clone()),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert_eq!(questions.requests.load(Ordering::SeqCst), 0);
        let other = ExecCommandTool::new(
            tool.host.clone(),
            questions.clone(),
            workspace.clone(),
            types::RunId::new(),
            ToolScope::Main,
            command_sessions(),
        )
        .with_approval_policies(policy, test_session_key(&workspace, "other.jsonl"));
        other
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "exec_command".to_owned(),
                    arguments: json!({"cmd": "printf hi"}),
                },
                test_context(questions.clone()),
            )
            .await
            .expect("execute");
        assert_eq!(questions.requests.load(Ordering::SeqCst), 1);
    }

    fn test_session_key(workspace: &crate::contracts::WorkspaceId, file: &str) -> SessionKey {
        SessionKey::from_parts(
            workspace,
            &crate::contracts::SessionFile::parse(file).expect("session file"),
        )
    }

    #[test]
    fn approval_policy_is_per_session_and_revocable() {
        let policies = SandboxedCommandAutoApprove::default();
        let workspace = crate::contracts::WorkspaceId::new();
        let session = test_session_key(&workspace, "current.jsonl");
        let other = test_session_key(&workspace, "other.jsonl");
        let other_workspace =
            test_session_key(&crate::contracts::WorkspaceId::new(), "current.jsonl");
        let unknown = vec!["/bin/sh".to_owned(), "-c".to_owned(), "make".to_owned()];
        assert_eq!(
            policies.policy(&session),
            AgentApprovalPolicy::AskForApproval
        );
        assert!(!policies.allows(&session));
        assert!(command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            policies.policy(&session)
        ));
        policies.set_policy(session.clone(), AgentApprovalPolicy::ApproveForMe);
        assert_eq!(policies.policy(&session), AgentApprovalPolicy::ApproveForMe);
        assert!(policies.allows(&session));
        assert_eq!(policies.policy(&other), AgentApprovalPolicy::AskForApproval);
        assert_eq!(
            policies.policy(&other_workspace),
            AgentApprovalPolicy::AskForApproval
        );
        assert!(!command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            policies.policy(&session)
        ));
        policies.set_policy(session.clone(), AgentApprovalPolicy::FullAccess);
        assert_eq!(policies.policy(&session), AgentApprovalPolicy::FullAccess);
        assert!(policies.allows(&session));
        policies.revoke(&session);
        assert_eq!(
            policies.policy(&session),
            AgentApprovalPolicy::AskForApproval
        );
        assert!(!policies.allows(&session));
        assert!(command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            policies.policy(&session)
        ));
    }

    #[test]
    fn three_approval_tiers_govern_command_prompts() {
        let safe = vec!["ls".to_owned()];
        let unknown = vec!["/bin/sh".to_owned(), "-c".to_owned(), "make".to_owned()];
        assert!(!command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &safe,
            AgentApprovalPolicy::AskForApproval
        ));
        assert!(command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            AgentApprovalPolicy::AskForApproval
        ));
        assert!(command_needs_approval(
            ToolScope::Main,
            true,
            false,
            &safe,
            AgentApprovalPolicy::AskForApproval
        ));
        assert!(!command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            AgentApprovalPolicy::ApproveForMe
        ));
        assert!(command_needs_approval(
            ToolScope::Main,
            true,
            false,
            &unknown,
            AgentApprovalPolicy::ApproveForMe
        ));
        assert!(!command_needs_approval(
            ToolScope::Main,
            false,
            false,
            &unknown,
            AgentApprovalPolicy::FullAccess
        ));
        assert!(!command_needs_approval(
            ToolScope::Main,
            true,
            false,
            &unknown,
            AgentApprovalPolicy::FullAccess
        ));
        assert!(!command_needs_approval(
            ToolScope::Scheduled,
            false,
            false,
            &unknown,
            AgentApprovalPolicy::FullAccess
        ));
    }

    #[test]
    fn full_access_never_weakens_plan_or_scheduled_boundaries() {
        assert_eq!(
            effective_approval_policy(ToolScope::Main, true, AgentApprovalPolicy::FullAccess),
            AgentApprovalPolicy::AskForApproval
        );
        assert_eq!(
            effective_approval_policy(ToolScope::Scheduled, false, AgentApprovalPolicy::FullAccess),
            AgentApprovalPolicy::AskForApproval
        );
        assert_eq!(
            resolve_unsandboxed(
                ToolScope::Main,
                false,
                false,
                AgentApprovalPolicy::FullAccess
            ),
            Some(true)
        );
        assert_eq!(
            resolve_unsandboxed(
                ToolScope::Main,
                false,
                false,
                AgentApprovalPolicy::ApproveForMe
            ),
            Some(false)
        );
        assert_eq!(
            resolve_unsandboxed(
                ToolScope::Main,
                true,
                false,
                AgentApprovalPolicy::FullAccess
            ),
            Some(false)
        );
        assert_eq!(
            resolve_unsandboxed(ToolScope::Main, true, true, AgentApprovalPolicy::FullAccess),
            None
        );
        assert_eq!(
            resolve_unsandboxed(
                ToolScope::Scheduled,
                false,
                false,
                AgentApprovalPolicy::FullAccess
            ),
            Some(false)
        );
        assert_eq!(
            resolve_unsandboxed(
                ToolScope::Scheduled,
                false,
                true,
                AgentApprovalPolicy::FullAccess
            ),
            None
        );
        let unknown = vec!["/bin/sh".to_owned(), "-c".to_owned(), "make".to_owned()];
        assert!(command_needs_approval(
            ToolScope::Main,
            false,
            true,
            &unknown,
            AgentApprovalPolicy::FullAccess
        ));
        assert!(patch_needs_approval(
            ToolScope::Main,
            true,
            AgentApprovalPolicy::FullAccess
        ));
        assert!(!patch_needs_approval(
            ToolScope::Main,
            false,
            AgentApprovalPolicy::FullAccess
        ));
        assert!(patch_needs_approval(
            ToolScope::Main,
            false,
            AgentApprovalPolicy::ApproveForMe
        ));
        assert!(!patch_needs_approval(
            ToolScope::Scheduled,
            false,
            AgentApprovalPolicy::FullAccess
        ));
    }

    #[tokio::test]
    async fn patch_approval_is_still_asked_when_sandboxed_commands_are_auto_approved() {
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let workspace = crate::contracts::WorkspaceId::new();
        let policies = SandboxedCommandAutoApprove::default();
        let session = test_session_key(&workspace, "patch.jsonl");
        policies.set_policy(session.clone(), AgentApprovalPolicy::ApproveForMe);
        let tool = ApplyPatchTool::new(
            Arc::new(UnusedHost),
            questions.clone(),
            workspace,
            types::RunId::new(),
            ToolScope::Main,
        )
        .with_approval_policies(policies, session);
        assert!(
            tool.execute(
                ToolInvocation {
                    call_id: "patch".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Add File: note.txt\n+hello\n*** End Patch"
                    }),
                },
                test_context(questions.clone()),
            )
            .await
            .is_err()
        );
        assert_eq!(questions.requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn full_access_skips_patch_approval_in_interactive_runs() {
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let workspace = crate::contracts::WorkspaceId::new();
        let policies = SandboxedCommandAutoApprove::default();
        let session = test_session_key(&workspace, "full-patch.jsonl");
        policies.set_policy(session.clone(), AgentApprovalPolicy::FullAccess);
        let tool = ApplyPatchTool::new(
            Arc::new(UnusedHost),
            questions.clone(),
            workspace,
            types::RunId::new(),
            ToolScope::Main,
        )
        .with_approval_policies(policies, session);
        assert!(
            tool.execute(
                ToolInvocation {
                    call_id: "patch".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Add File: note.txt\n+hello\n*** End Patch"
                    }),
                },
                test_context(questions.clone()),
            )
            .await
            .is_err()
        );
        assert_eq!(questions.requests.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn full_access_still_asks_for_patch_approval_in_plan_mode() {
        let questions = Arc::new(TestQuestions {
            decision: crate::contracts::ApprovalDecision::Approved,
            requests: AtomicUsize::new(0),
        });
        let workspace = crate::contracts::WorkspaceId::new();
        let policies = SandboxedCommandAutoApprove::default();
        let session = test_session_key(&workspace, "full-plan-patch.jsonl");
        policies.set_policy(session.clone(), AgentApprovalPolicy::FullAccess);
        let tool = ApplyPatchTool::new(
            Arc::new(UnusedHost),
            questions.clone(),
            workspace,
            types::RunId::new(),
            ToolScope::Main,
        )
        .with_approval_policies(policies, session);
        assert!(
            tool.execute(
                ToolInvocation {
                    call_id: "patch".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Add File: note.txt\n+hello\n*** End Patch"
                    }),
                },
                test_context(questions.clone()).with_plan_active(true),
            )
            .await
            .is_err()
        );
        assert_eq!(questions.requests.load(Ordering::SeqCst), 1);
    }

    struct UnusedHost;

    impl ExecutionHost for UnusedHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ExecutionEnvironment, AgentError>> {
            Box::pin(async { Err(AgentError::SandboxUnavailable) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn crate::contracts::WorkspaceFiles>, AgentError>> {
            Box::pin(async { Err(AgentError::SessionNotFound) })
        }
    }

    struct DeniedQuestions;

    impl crate::contracts::QuestionSink for DeniedQuestions {
        fn ask(
            &self,
            _request: crate::contracts::QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<crate::contracts::QuestionAnswer, AgentError>> {
            Box::pin(async { Ok(crate::contracts::QuestionAnswer::default()) })
        }
    }

    struct ApprovingQuestions;

    impl crate::contracts::QuestionSink for ApprovingQuestions {
        fn ask(
            &self,
            _request: crate::contracts::QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<crate::contracts::QuestionAnswer, AgentError>> {
            Box::pin(async { Ok(crate::contracts::QuestionAnswer::default()) })
        }

        fn approve<'a>(
            &'a self,
            _request: ApprovalRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ApprovalDecision, AgentError>> {
            Box::pin(async { Ok(crate::contracts::ApprovalDecision::Approved) })
        }
    }

    struct ManagedPatchHost {
        applied: Arc<Mutex<Vec<crate::contracts::WorkspaceFileEdit>>>,
        snapshots: HashMap<String, Vec<u8>>,
    }

    impl ExecutionHost for ManagedPatchHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ExecutionEnvironment, AgentError>> {
            Box::pin(async { Err(AgentError::SandboxUnavailable) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn crate::contracts::WorkspaceFiles>, AgentError>> {
            Box::pin(async { Err(AgentError::SessionNotFound) })
        }

        fn read_managed<'a>(
            &'a self,
            _request: ExecutionRequest,
            paths: Vec<String>,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Option<Vec<crate::contracts::ManagedFileSnapshot>>, AgentError>>
        {
            let snapshots = self.snapshots.clone();
            Box::pin(async move {
                Ok(Some(
                    paths
                        .into_iter()
                        .filter_map(|path| {
                            let bytes = snapshots.get(&path)?;
                            Some(crate::contracts::ManagedFileSnapshot::new(
                                path,
                                bytes.clone(),
                                "rev-1",
                            ))
                        })
                        .collect(),
                ))
            })
        }

        fn apply_managed_patch<'a>(
            &'a self,
            _request: ExecutionRequest,
            _context: ToolContext,
            _call_id: String,
            changes: Vec<crate::contracts::WorkspaceFileEdit>,
        ) -> BoxFuture<'a, Result<Option<ToolOutput>, ToolError>> {
            let applied = self.applied.clone();
            Box::pin(async move {
                applied.lock().expect("applied").extend(changes);
                Ok(Some(ToolOutput::text("托管补丁已应用").with_details(
                    json!({"diagnostics": [{"code": "project_model.ok"}]}),
                )))
            })
        }
    }

    #[derive(Default)]
    struct MemoryFiles {
        files: Mutex<HashMap<PathBuf, Vec<u8>>>,
    }

    impl crate::contracts::WorkspaceFiles for MemoryFiles {
        fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
            Box::pin(async move {
                self.files
                    .lock()
                    .expect("files")
                    .get(&path)
                    .cloned()
                    .ok_or(AgentError::SessionNotFound)
            })
        }

        fn write(&self, path: PathBuf, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                self.files.lock().expect("files").insert(path, bytes);
                Ok(())
            })
        }

        fn metadata(
            &self,
            path: PathBuf,
        ) -> BoxFuture<'_, Result<crate::contracts::WorkspaceFileMetadata, AgentError>> {
            Box::pin(async move {
                let size = self
                    .files
                    .lock()
                    .expect("files")
                    .get(&path)
                    .map(|bytes| bytes.len() as u64)
                    .ok_or(AgentError::SessionNotFound)?;
                Ok(crate::contracts::WorkspaceFileMetadata {
                    is_directory: false,
                    is_file: true,
                    is_symlink: false,
                    size,
                    modified_at_ms: 0,
                })
            })
        }

        fn create_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                self.files.lock().expect("files").remove(&path);
                Ok(())
            })
        }

        fn remove_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                let mut files = self.files.lock().expect("files");
                let bytes = files
                    .get(&from)
                    .cloned()
                    .ok_or(AgentError::SessionNotFound)?;
                files.insert(to, bytes);
                Ok(())
            })
        }

        fn list(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<Vec<crate::contracts::WorkspaceDirectoryEntry>, AgentError>>
        {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct LegacyPatchHost {
        root: PathBuf,
        files: Arc<MemoryFiles>,
    }

    impl ExecutionHost for LegacyPatchHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ExecutionEnvironment, AgentError>> {
            let environment = crate::contracts::ExecutionEnvironment::new(
                self.root.clone(),
                Vec::new(),
                self.root.clone(),
            );
            Box::pin(async move { Ok(environment) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn crate::contracts::WorkspaceFiles>, AgentError>> {
            let files = self.files.clone();
            Box::pin(async move { Ok(files as Arc<dyn crate::contracts::WorkspaceFiles>) })
        }
    }

    #[tokio::test]
    async fn managed_patch_branch_skips_the_legacy_file_port() {
        let applied = Arc::new(Mutex::new(Vec::new()));
        let host = Arc::new(ManagedPatchHost {
            applied: applied.clone(),
            snapshots: HashMap::from([("a.txt".to_owned(), b"old\n".to_vec())]),
        });
        let tool = ApplyPatchTool::new(
            host,
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch"
                    }),
                },
                test_context(Arc::new(ApprovingQuestions)),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert!(output.text_content().contains("托管补丁已应用"));
        assert_eq!(
            output
                .details
                .as_ref()
                .and_then(|details| details.get("diagnostics")),
            Some(&json!([{"code": "project_model.ok"}]))
        );
        assert!(
            output
                .details
                .as_ref()
                .and_then(|details| details.get("files"))
                .is_some()
        );
        let edits = applied.lock().expect("applied");
        assert_eq!(edits.len(), 1);
        assert!(matches!(
            edits.first(),
            Some(crate::contracts::WorkspaceFileEdit::Replace { path, .. }) if path == "a.txt"
        ));
    }

    #[tokio::test]
    async fn legacy_patch_branch_still_writes_through_workspace_files() {
        let root = tempfile::tempdir().expect("tempdir");
        let files = Arc::new(MemoryFiles::default());
        files
            .files
            .lock()
            .expect("files")
            .insert(root.path().join("a.txt"), b"old\n".to_vec());
        let host = Arc::new(LegacyPatchHost {
            root: root.path().to_path_buf(),
            files: files.clone(),
        });
        let tool = ApplyPatchTool::new(
            host,
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": format!(
                            "*** Begin Patch\n*** Update File: {}\n@@\n-old\n+new\n*** End Patch",
                            root.path().join("a.txt").display()
                        )
                    }),
                },
                test_context(Arc::new(ApprovingQuestions)),
            )
            .await
            .expect("execute");
        assert!(!output.failed);
        assert_eq!(output.text_content(), "补丁已应用");
        assert_eq!(
            files
                .files
                .lock()
                .expect("files")
                .get(&root.path().join("a.txt"))
                .cloned(),
            Some(b"new\n".to_vec())
        );
    }

    struct RefusingManagedHost;

    impl ExecutionHost for RefusingManagedHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<crate::contracts::ExecutionEnvironment, AgentError>> {
            Box::pin(async { Err(AgentError::SandboxUnavailable) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn crate::contracts::WorkspaceFiles>, AgentError>> {
            Box::pin(async { Err(AgentError::SessionNotFound) })
        }

        fn read_managed<'a>(
            &'a self,
            _request: ExecutionRequest,
            paths: Vec<String>,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Option<Vec<crate::contracts::ManagedFileSnapshot>>, AgentError>>
        {
            Box::pin(async move {
                Ok(Some(
                    paths
                        .into_iter()
                        .map(|path| {
                            crate::contracts::ManagedFileSnapshot::new(
                                path,
                                b"old\n".to_vec(),
                                "rev-1",
                            )
                        })
                        .collect(),
                ))
            })
        }

        fn apply_managed_patch<'a>(
            &'a self,
            _request: ExecutionRequest,
            _context: ToolContext,
            _call_id: String,
            _changes: Vec<crate::contracts::WorkspaceFileEdit>,
        ) -> BoxFuture<'a, Result<Option<ToolOutput>, ToolError>> {
            Box::pin(async { Ok(None) })
        }
    }

    #[tokio::test]
    async fn managed_patch_does_not_fall_back_when_application_is_unavailable() {
        let host = Arc::new(RefusingManagedHost);
        let tool = ApplyPatchTool::new(
            host,
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        let result = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch"
                    }),
                },
                test_context(Arc::new(ApprovingQuestions)),
            )
            .await;
        assert!(result.is_err());
    }

    async fn execute_managed_patch(
        host: Arc<ManagedPatchHost>,
        patch: &str,
    ) -> Result<ToolOutput, ToolError> {
        let tool = ApplyPatchTool::new(
            host,
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        tool.execute(
            ToolInvocation {
                call_id: "call".to_owned(),
                name: "apply_patch".to_owned(),
                arguments: json!({"patch": patch}),
            },
            test_context(Arc::new(ApprovingQuestions)),
        )
        .await
    }

    #[tokio::test]
    async fn managed_patch_errors_report_recoverable_location_context() {
        let applied = Arc::new(Mutex::new(Vec::new()));
        let host = Arc::new(ManagedPatchHost {
            applied: applied.clone(),
            snapshots: HashMap::from([("a.txt".to_owned(), b"old\n".to_vec())]),
        });
        let output = execute_managed_patch(
            host.clone(),
            "*** Begin Patch\n*** Update File: a.txt\n@@\n?bad\n*** End Patch",
        )
        .await
        .expect("syntax output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("syntax details");
        assert_eq!(details.get("code"), Some(&json!("patch.syntax")));
        assert_eq!(details.get("line"), Some(&json!(4)));
        assert!(
            output
                .text_content()
                .contains("补丁语法错误（补丁第 4 行）")
        );
        let output = execute_managed_patch(
            host.clone(),
            "*** Begin Patch\n*** Update File: missing.txt\n@@\n-old\n+new\n*** End Patch",
        )
        .await
        .expect("missing output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("missing details");
        assert_eq!(details.get("code"), Some(&json!("patch.missing_file")));
        assert_eq!(details.get("path"), Some(&json!("missing.txt")));
        assert!(output.text_content().contains("文件 missing.txt 不存在"));
        let output = execute_managed_patch(
            host.clone(),
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-older\n+new\n*** End Patch",
        )
        .await
        .expect("mismatch output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("mismatch details");
        assert_eq!(details.get("code"), Some(&json!("patch.mismatch")));
        assert_eq!(details.get("path"), Some(&json!("a.txt")));
        assert_eq!(details.get("hunk"), Some(&json!(1)));
        assert_eq!(details.get("patchLine"), Some(&json!(3)));
        let message = output.text_content();
        assert!(message.contains("a.txt 的 hunk 1（补丁第 3 行）"));
        assert!(message.contains("重新读取 a.txt"));
        assert!(applied.lock().expect("applied").is_empty());
        let output = execute_managed_patch(
            host.clone(),
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Update File: a.txt\n@@\n-other\n+newer\n*** End Patch",
        )
        .await
        .expect("duplicate output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("duplicate details");
        assert_eq!(details.get("code"), Some(&json!("patch.duplicate_file")));
        assert_eq!(details.get("path"), Some(&json!("a.txt")));
        assert_eq!(details.get("line"), Some(&json!(6)));
        let ambiguous_host = Arc::new(ManagedPatchHost {
            applied: Arc::new(Mutex::new(Vec::new())),
            snapshots: HashMap::from([("a.txt".to_owned(), b"x\ny\nx\ny\n".to_vec())]),
        });
        let output = execute_managed_patch(
            ambiguous_host,
            "*** Begin Patch\n*** Update File: a.txt\n@@\n x\n-y\n+z\n*** End Patch",
        )
        .await
        .expect("ambiguous output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("ambiguous details");
        assert_eq!(details.get("code"), Some(&json!("patch.ambiguous")));
        assert_eq!(details.get("matches"), Some(&json!(2)));
        assert_eq!(details.get("firstMatchLine"), Some(&json!(1)));
        let message = output.text_content();
        assert!(message.contains("hunk 1（补丁第 3 行）在文件中匹配到 2 处"));
        assert!(message.contains("首个匹配从第 1 行开始"));
    }

    #[tokio::test]
    async fn legacy_patch_failure_carries_stable_code_and_relative_path() {
        let root = tempfile::tempdir().expect("tempdir");
        let files = Arc::new(MemoryFiles::default());
        files
            .files
            .lock()
            .expect("files")
            .insert(root.path().join("a.txt"), vec![0xff, 0xfe]);
        let host = Arc::new(LegacyPatchHost {
            root: root.path().to_path_buf(),
            files: files.clone(),
        });
        let tool = ApplyPatchTool::new(
            host,
            Arc::new(ApprovingQuestions),
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            ToolScope::Main,
        );
        let output = tool
            .execute(
                ToolInvocation {
                    call_id: "call".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: json!({
                        "patch": "*** Begin Patch\n*** Update File: a.txt\n@@\n-a\n+b\n*** End Patch"
                    }),
                },
                test_context(Arc::new(ApprovingQuestions)),
            )
            .await
            .expect("legacy decode failure output");
        assert!(output.failed);
        let details = output.details.as_ref().expect("details");
        assert_eq!(details.get("code"), Some(&json!("patch.decode")));
        assert_eq!(details.get("path"), Some(&json!("a.txt")));
        assert!(
            !output
                .text_content()
                .contains(root.path().to_str().unwrap_or_default())
        );
    }
    #[test]
    fn plugin_tool_approval_follows_policy_and_access_matrix() {
        use super::{PluginToolApprovalOutcome, plugin_tool_approval};
        let policies = [
            AgentApprovalPolicy::AskForApproval,
            AgentApprovalPolicy::ApproveForMe,
            AgentApprovalPolicy::FullAccess,
        ];
        for policy in policies {
            assert!(matches!(
                plugin_tool_approval(ToolAccess::ReadOnly, policy, ToolScope::Main),
                PluginToolApprovalOutcome::Execute
            ));
            match policy {
                AgentApprovalPolicy::AskForApproval | AgentApprovalPolicy::ApproveForMe => {
                    assert!(matches!(
                        plugin_tool_approval(ToolAccess::Mutating, policy, ToolScope::Main),
                        PluginToolApprovalOutcome::Ask
                    ));
                }
                AgentApprovalPolicy::FullAccess => {
                    assert!(matches!(
                        plugin_tool_approval(ToolAccess::Mutating, policy, ToolScope::Main),
                        PluginToolApprovalOutcome::Execute
                    ));
                }
            }
        }
    }

    #[test]
    fn scheduled_plugin_tool_approval_requires_foreground_confirmation() {
        use super::{PluginToolApprovalOutcome, plugin_tool_approval};
        assert!(matches!(
            plugin_tool_approval(
                ToolAccess::Mutating,
                AgentApprovalPolicy::AskForApproval,
                ToolScope::Scheduled
            ),
            PluginToolApprovalOutcome::ForegroundRequired
        ));
        assert!(matches!(
            plugin_tool_approval(
                ToolAccess::Mutating,
                AgentApprovalPolicy::ApproveForMe,
                ToolScope::Scheduled
            ),
            PluginToolApprovalOutcome::ForegroundRequired
        ));
        assert!(matches!(
            plugin_tool_approval(
                ToolAccess::ReadOnly,
                AgentApprovalPolicy::AskForApproval,
                ToolScope::Scheduled
            ),
            PluginToolApprovalOutcome::Execute
        ));
        assert!(matches!(
            plugin_tool_approval(
                ToolAccess::Mutating,
                AgentApprovalPolicy::FullAccess,
                ToolScope::Scheduled
            ),
            PluginToolApprovalOutcome::Execute
        ));
    }
}
