use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::contracts::{AgentError, ExecutionEnvironment};

pub(crate) const MACOS_PATH_TO_SEATBELT_EXECUTABLE: &str = "/usr/bin/sandbox-exec";
const MAX_PIPE_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const PIPE_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);
use crate::codex::SEATBELT_BASE_POLICY as BASE_POLICY;
use crate::codex::SEATBELT_PREFERENCES_POLICY as PREFERENCES_POLICY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SandboxPolicy {
    ReadOnly,
    WorkspaceWrite,
}

#[derive(Clone, Debug)]
pub(crate) struct CommandRequest {
    pub argv: Vec<String>,
    pub working_directory: PathBuf,
    pub environment: Vec<(String, String)>,
    pub timeout: Option<Duration>,
    pub unsandboxed: bool,
    pub policy: SandboxPolicy,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub sandboxed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SandboxError {
    #[error("sandbox is unavailable")]
    Unavailable,
    #[error("command failed to start")]
    Spawn,
    #[error("command io failed")]
    Io,
    #[error("command was cancelled")]
    Cancelled,
}

impl From<SandboxError> for AgentError {
    fn from(error: SandboxError) -> Self {
        match error {
            SandboxError::Unavailable => Self::SandboxUnavailable,
            SandboxError::Spawn | SandboxError::Io => Self::ToolFailed,
            SandboxError::Cancelled => Self::Cancelled,
        }
    }
}

pub(crate) fn available() -> bool {
    cfg!(target_os = "macos") && Path::new(MACOS_PATH_TO_SEATBELT_EXECUTABLE).is_file()
}

pub(crate) fn build_profile(policy: SandboxPolicy, environment: &ExecutionEnvironment) -> String {
    let mut profile = String::new();
    profile.push_str(BASE_POLICY);
    profile.push('\n');
    profile.push_str(PREFERENCES_POLICY);
    profile.push('\n');
    profile.push_str("(allow file-read*)\n");
    profile.push_str("(deny network*)\n");
    match policy {
        SandboxPolicy::ReadOnly => {
            profile.push_str("(deny file-write*)\n");
        }
        SandboxPolicy::WorkspaceWrite => {
            let root = canonical(&environment.root);
            let temporary = canonical(&environment.temporary_directory);
            profile.push_str("(allow file-write*");
            profile.push_str(&format!(" (subpath {})", quote(&root)));
            profile.push_str(&format!(" (subpath {})", quote(&temporary)));
            profile.push_str(")\n");
            for protected in &environment.protected_paths {
                let path = if protected.is_absolute() {
                    protected.clone()
                } else {
                    environment.root.join(protected)
                };
                profile.push_str(&format!(
                    "(deny file-write* (subpath {}))\n",
                    quote(&canonical(&path))
                ));
            }
        }
    }
    profile
}

fn canonical(path: &Path) -> PathBuf {
    if let Ok(resolved) = path.canonicalize() {
        return resolved;
    }
    let normalized = crate::execution::normalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut current = normalized.as_path();
    let mut tail = Vec::new();
    while let Some(parent) = current.parent() {
        if let Some(name) = current.file_name() {
            tail.push(name.to_os_string());
        }
        if let Ok(resolved) = parent.canonicalize() {
            let mut result = resolved;
            for component in tail.into_iter().rev() {
                result.push(component);
            }
            return result;
        }
        current = parent;
    }
    normalized
}

fn quote(path: &Path) -> String {
    let text = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{text}\"")
}

pub(crate) async fn run(
    request: CommandRequest,
    environment: &ExecutionEnvironment,
    cancel: &types::CancellationToken,
) -> Result<CommandResult, SandboxError> {
    if !cfg!(target_os = "macos") {
        return Err(SandboxError::Unavailable);
    }
    if request.argv.is_empty() {
        return Err(SandboxError::Spawn);
    }
    if !request.unsandboxed && !available() {
        return Err(SandboxError::Unavailable);
    }
    let mut command = if request.unsandboxed {
        Command::new(&request.argv[0])
    } else {
        let mut command = Command::new(MACOS_PATH_TO_SEATBELT_EXECUTABLE);
        command.arg("-p");
        command.arg(build_profile(request.policy, environment));
        command.arg("--");
        command.arg(&request.argv[0]);
        command
    };
    for argument in request.argv.iter().skip(1) {
        command.arg(argument);
    }
    command
        .current_dir(&request.working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command.env_clear();
    command.envs(request.environment.iter().map(|(key, value)| (key, value)));
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().map_err(|_| SandboxError::Spawn)?;
    let process_id = child.id();
    let stdout = child.stdout.take().ok_or(SandboxError::Io)?;
    let stderr = child.stderr.take().ok_or(SandboxError::Io)?;
    let stdout_task = tokio::spawn(read_bounded(stdout, MAX_PIPE_CAPTURE_BYTES));
    let mut stdout_guard = TaskAbortGuard::new(stdout_task.abort_handle());
    let stderr_task = tokio::spawn(read_bounded(stderr, MAX_PIPE_CAPTURE_BYTES));
    let mut stderr_guard = TaskAbortGuard::new(stderr_task.abort_handle());
    let mut timed_out = false;
    let status = tokio::select! {
        status = child.wait() => Some(status.map_err(|_| SandboxError::Io)?),
        _ = cancel.cancelled() => {
            terminate(process_id).await;
            if tokio::time::timeout(PIPE_DRAIN_TIMEOUT, child.wait())
                .await
                .is_err()
            {
                logging::debug!("agent.sandbox_cleanup_failed");
            }
            return Err(SandboxError::Cancelled);
        }
        _ = wait_timeout(request.timeout) => {
            timed_out = true;
            terminate(process_id).await;
            let waited = tokio::select! {
                _ = cancel.cancelled() => {
                    return Err(SandboxError::Cancelled);
                }
                result = tokio::time::timeout(PIPE_DRAIN_TIMEOUT, child.wait()) => result,
            };
            match waited {
                Ok(Ok(status)) => Some(status),
                Ok(Err(_)) => return Err(SandboxError::Io),
                Err(_) => {
                    logging::debug!("agent.sandbox_timeout_wait_expired");
                    None
                }
            }
        }
    };
    let stdout = drain_pipe(stdout_task).await?;
    stdout_guard.disarm();
    let stderr = drain_pipe(stderr_task).await?;
    stderr_guard.disarm();
    Ok(CommandResult {
        exit_code: status.and_then(|status| status.code()),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
        sandboxed: !request.unsandboxed,
    })
}

async fn read_bounded<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> std::io::Result<Vec<u8>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        if buffer.len() < limit {
            let remaining = limit - buffer.len();
            buffer.extend_from_slice(&chunk[..read.min(remaining)]);
        }
    }
    Ok(buffer)
}

struct TaskAbortGuard(Option<tokio::task::AbortHandle>);

impl TaskAbortGuard {
    fn new(handle: tokio::task::AbortHandle) -> Self {
        Self(Some(handle))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TaskAbortGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

async fn drain_pipe(
    mut task: tokio::task::JoinHandle<std::io::Result<Vec<u8>>>,
) -> Result<Vec<u8>, SandboxError> {
    match tokio::time::timeout(PIPE_DRAIN_TIMEOUT, &mut task).await {
        Ok(Ok(Ok(bytes))) => Ok(bytes),
        Ok(Ok(Err(_))) | Ok(Err(_)) => Err(SandboxError::Io),
        Err(_) => {
            task.abort();
            Ok(Vec::new())
        }
    }
}

async fn wait_timeout(timeout: Option<Duration>) {
    match timeout {
        Some(timeout) => tokio::time::sleep(timeout).await,
        None => std::future::pending().await,
    }
}

async fn terminate(process_id: Option<u32>) {
    if let Some(process_id) = process_id
        && let Err(error) = Command::new("/bin/kill")
            .arg("-KILL")
            .arg(format!("-{process_id}"))
            .status()
            .await
    {
        logging::debug!(error = %error, "agent.sandbox_cleanup_failed");
    }
}

pub(crate) fn environment_from(environment: &ExecutionEnvironment) -> Vec<(String, String)> {
    environment_from_vars(environment, std::env::vars())
}

fn environment_from_vars(
    environment: &ExecutionEnvironment,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for (key, value) in inherited {
        let upper = key.to_ascii_uppercase();
        if is_sensitive(&key) || matches!(upper.as_str(), "PWD" | "TMPDIR" | "TEMP" | "TMP") {
            continue;
        }
        values.push((key, value));
    }
    values.push((
        "PWD".to_owned(),
        environment.root.to_string_lossy().into_owned(),
    ));
    let temporary = canonical(&environment.temporary_directory)
        .to_string_lossy()
        .into_owned();
    for key in ["TMPDIR", "TEMP", "TMP"] {
        values.push((key.to_owned(), temporary.clone()));
    }
    values
}

fn is_sensitive(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.contains("KEY")
        || upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("CREDENTIAL")
        || upper.starts_with("AWS_")
        || upper.starts_with("OPENAI_")
        || upper.starts_with("ANTHROPIC_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> ExecutionEnvironment {
        ExecutionEnvironment {
            root: PathBuf::from("/tmp/openflow-root"),
            protected_paths: vec![PathBuf::from(".agent"), PathBuf::from("canvas.json")],
            temporary_directory: PathBuf::from("/tmp/openflow-tmp"),
        }
    }

    #[test]
    fn read_only_profile_denies_writes() {
        let profile = build_profile(SandboxPolicy::ReadOnly, &environment());
        assert!(profile.contains("(deny file-write*)"));
        assert!(profile.contains("(deny network*)"));
        assert!(!profile.contains("(allow file-write* (subpath"));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn cancellation_terminates_the_process_group() {
        let root = tempfile::tempdir().expect("tempdir");
        let environment = ExecutionEnvironment {
            root: root.path().to_path_buf(),
            protected_paths: Vec::new(),
            temporary_directory: root.path().to_path_buf(),
        };
        let cancel = types::CancellationToken::new();
        let token = cancel.clone();
        let started = std::time::Instant::now();
        let task = tokio::spawn(async move {
            run(
                CommandRequest {
                    argv: vec!["/bin/sh".to_owned(), "-c".to_owned(), "sleep 10".to_owned()],
                    working_directory: root.path().to_path_buf(),
                    environment: Vec::new(),
                    timeout: None,
                    unsandboxed: false,
                    policy: SandboxPolicy::WorkspaceWrite,
                },
                &environment,
                &cancel,
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        token.cancel();
        let result = task.await.expect("join");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(result, Err(SandboxError::Cancelled));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn sandboxed_shell_reads_stdin() {
        use std::io::Write;
        let root = tempfile::tempdir().expect("tempdir");
        let environment = ExecutionEnvironment {
            root: root.path().to_path_buf(),
            protected_paths: Vec::new(),
            temporary_directory: root.path().to_path_buf(),
        };
        let profile = build_profile(SandboxPolicy::WorkspaceWrite, &environment);
        let mut child = std::process::Command::new("/usr/bin/sandbox-exec")
            .arg("-p")
            .arg(profile)
            .arg("--")
            .arg("/bin/sh")
            .arg("-c")
            .arg("read line; printf 'got:%s' \"$line\"")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        tokio::time::sleep(Duration::from_millis(100)).await;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(b"hello\n")
            .expect("write");
        let output = child.wait_with_output().expect("wait");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "got:hello");
    }

    #[test]
    fn environment_from_sets_private_temporary_directory_without_duplicates() {
        let environment = environment();
        let values = environment_from(&environment);
        let expected = canonical(&environment.temporary_directory)
            .to_string_lossy()
            .into_owned();
        for key in ["TMPDIR", "TEMP", "TMP"] {
            let matches = values
                .iter()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>();
            assert_eq!(matches, vec![expected.as_str()]);
        }
        let pwd = values
            .iter()
            .filter(|(name, _)| name == "PWD")
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>();
        let root = environment.root.to_string_lossy().into_owned();
        assert_eq!(pwd, vec![root.as_str()]);
    }

    #[test]
    fn environment_from_vars_filters_overrides_and_sensitive_keys() {
        let environment = environment();
        let values = environment_from_vars(
            &environment,
            vec![
                ("PATH".to_owned(), "/usr/bin".to_owned()),
                ("PWD".to_owned(), "/host/pwd".to_owned()),
                ("pwd".to_owned(), "/host/lower".to_owned()),
                ("TMPDIR".to_owned(), "/host/tmp".to_owned()),
                ("temp".to_owned(), "/host/temp".to_owned()),
                ("TMP".to_owned(), "/host/tmp2".to_owned()),
                ("OPENAI_API_KEY".to_owned(), "secret".to_owned()),
                ("MY_TOKEN".to_owned(), "secret".to_owned()),
                ("PASSWORD".to_owned(), "secret".to_owned()),
            ],
        );
        assert!(values.contains(&("PATH".to_owned(), "/usr/bin".to_owned())));
        for filtered in [
            "/host/pwd",
            "/host/lower",
            "/host/tmp",
            "/host/temp",
            "/host/tmp2",
            "secret",
        ] {
            assert!(values.iter().all(|(_, value)| value != filtered));
        }
        assert_eq!(
            values
                .iter()
                .filter(|(name, _)| matches!(name.as_str(), "PWD" | "TMPDIR" | "TEMP" | "TMP"))
                .count(),
            4
        );
    }

    #[test]
    fn workspace_profile_allows_root_and_protects_metadata() {
        let profile = build_profile(SandboxPolicy::WorkspaceWrite, &environment());
        let root = canonical(Path::new("/tmp/openflow-root"));
        let temporary = canonical(Path::new("/tmp/openflow-tmp"));
        assert!(profile.contains(&format!("(subpath \"{}\")", root.display())));
        assert!(profile.contains(&format!("(subpath \"{}\")", temporary.display())));
        let agent = root.join(".agent");
        let canvas = root.join("canvas.json");
        assert!(profile.contains(&format!(
            "(deny file-write* (subpath \"{}\"))",
            agent.display()
        )));
        assert!(profile.contains(&format!(
            "(deny file-write* (subpath \"{}\"))",
            canvas.display()
        )));
    }
}
