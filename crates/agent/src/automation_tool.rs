use std::sync::Weak;

use chrono::{SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::automation;
use crate::contracts::{
    AgentError, Automation, AutomationCommand, AutomationInput, AutomationSchedule, ExecutionMode,
    ModelSelection, SessionFile, ToolAccess, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput,
};
use crate::runtime::RuntimeInner;

pub(crate) struct ManageAutomationTool {
    pub(crate) inner: Weak<RuntimeInner>,
    pub(crate) selection: ModelSelection,
}

impl crate::contracts::Tool for ManageAutomationTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "manageAutomation",
            "Manage timers and automation tasks for this project. Only modify when the user explicitly asks to schedule, change, or run a task. create returns to the current conversation by default; choose new for an independent task that runs in a new conversation each time. after is seconds from now; once uses an ISO date-time with a UTC offset; interval is at least 300 seconds; daily/weekly use HH:mm and an IANA time zone, with Monday = 1 and Sunday = 7. Changes require id and revision; edit omitting destination preserves the original session. Use cancel to cancel a task, pause to temporarily stop future scheduling, and delete only to remove the record.",
            parameters(),
        )
        .with_prompt_snippet("Manage scheduled tasks")
        .with_execution_mode(ExecutionMode::Sequential)
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move { self.run(call, context).await })
    }
}

impl ManageAutomationTool {
    async fn run(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let command = parse_command(&call.arguments)?;
        let changing = !matches!(command, ManageCommand::List);
        if changing && context.plan_active() {
            return Err(ToolError::Denied("agent.plan_active".to_owned()));
        }
        let Some(inner) = self.inner.upgrade() else {
            return Err(ToolError::Failed("agent.run_finished".to_owned()));
        };
        let workspace = context.session.workspace().clone();
        let current_file = context.session.file().clone();
        let now = inner.dependencies.clock.wall_time_ms();
        let tasks = automation::list(inner.clone(), workspace.clone())
            .await
            .map_err(tool_error)?;
        let tasks = if changing {
            let update =
                build_command(command, &tasks, self.selection.clone(), &current_file, now)?;
            automation::update(inner.clone(), workspace, update)
                .await
                .map_err(tool_error)?
        } else {
            tasks
        };
        let output = describe(
            &tasks,
            &current_file,
            &inner.dependencies.environment.time_zone,
            now,
        )?;
        let text = serde_json::to_string(&output)
            .map_err(|_| ToolError::Failed("agent.invalid_command".to_owned()))?;
        Ok(ToolOutput::text(text))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Destination {
    Current,
    New,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum ManageCommand {
    List,
    Create {
        name: String,
        prompt: String,
        schedule: Value,
        #[serde(default)]
        destination: Option<Destination>,
    },
    Edit {
        id: String,
        revision: u64,
        name: String,
        prompt: String,
        schedule: Value,
        #[serde(default)]
        destination: Option<Destination>,
    },
    Pause {
        id: String,
        revision: u64,
    },
    Resume {
        id: String,
        revision: u64,
    },
    Run {
        id: String,
        revision: u64,
    },
    Cancel {
        id: String,
        revision: u64,
    },
    Delete {
        id: String,
        revision: u64,
    },
}

fn parse_command(value: &Value) -> Result<ManageCommand, ToolError> {
    let arguments = value.as_object().ok_or_else(|| invalid("command"))?;
    reject_unknown(arguments, &["command"])?;
    let value = arguments.get("command").ok_or_else(|| invalid("command"))?;
    let object = value.as_object().ok_or_else(|| invalid("command"))?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("command.action"))?;
    let allowed: &[&str] = match action {
        "list" => &["action"],
        "create" => &["action", "name", "prompt", "schedule", "destination"],
        "edit" => &[
            "action",
            "id",
            "revision",
            "name",
            "prompt",
            "schedule",
            "destination",
        ],
        "pause" | "resume" | "run" | "cancel" | "delete" => &["action", "id", "revision"],
        _ => return Err(invalid("command.action")),
    };
    reject_unknown(object, allowed)?;
    let command: ManageCommand =
        serde_json::from_value(value.clone()).map_err(|_| invalid("command"))?;
    validate_reference(&command)?;
    Ok(command)
}

fn validate_reference(command: &ManageCommand) -> Result<(), ToolError> {
    let reference = match command {
        ManageCommand::List | ManageCommand::Create { .. } => return Ok(()),
        ManageCommand::Edit { id, revision, .. }
        | ManageCommand::Pause { id, revision }
        | ManageCommand::Resume { id, revision }
        | ManageCommand::Run { id, revision }
        | ManageCommand::Cancel { id, revision }
        | ManageCommand::Delete { id, revision } => (id, revision),
    };
    if uuid::Uuid::parse_str(reference.0).is_err() || *reference.1 == 0 {
        return Err(invalid("command.reference"));
    }
    Ok(())
}

fn build_command(
    command: ManageCommand,
    tasks: &[Automation],
    selection: ModelSelection,
    current_file: &SessionFile,
    now: i64,
) -> Result<AutomationCommand, ToolError> {
    match command {
        ManageCommand::List => Err(invalid("command.action")),
        ManageCommand::Create {
            name,
            prompt,
            schedule,
            destination,
        } => {
            let schedule = parse_schedule(&schedule, now)?;
            let session_file = match destination {
                Some(Destination::New) => None,
                Some(Destination::Current) | None => Some(current_file.clone()),
            };
            Ok(AutomationCommand::Save {
                id: None,
                revision: None,
                input: AutomationInput {
                    name,
                    prompt,
                    schedule,
                    session_file,
                    provider_id: selection.provider_id,
                    model_id: selection.model_id,
                    thinking_level: selection.thinking_level,
                    protocol: Some(selection.protocol),
                },
            })
        }
        ManageCommand::Edit {
            id,
            revision,
            name,
            prompt,
            schedule,
            destination,
        } => {
            let schedule = parse_schedule(&schedule, now)?;
            let prior = tasks.iter().find(|task| task.id == id);
            let session_file = match destination {
                Some(Destination::New) => None,
                Some(Destination::Current) => Some(current_file.clone()),
                None => prior
                    .map(|task| task.input.session_file.clone())
                    .unwrap_or_else(|| Some(current_file.clone())),
            };
            let provider_id = prior
                .map(|task| task.input.provider_id.clone())
                .unwrap_or(selection.provider_id);
            let model_id = prior
                .map(|task| task.input.model_id.clone())
                .unwrap_or(selection.model_id);
            let thinking_level = prior
                .map(|task| task.input.thinking_level)
                .unwrap_or(selection.thinking_level);
            let protocol = prior
                .and_then(|task| task.input.protocol)
                .or(Some(selection.protocol));
            Ok(AutomationCommand::Save {
                id: Some(id),
                revision: Some(revision),
                input: AutomationInput {
                    name,
                    prompt,
                    schedule,
                    session_file,
                    provider_id,
                    model_id,
                    thinking_level,
                    protocol,
                },
            })
        }
        ManageCommand::Pause { id, revision } => Ok(AutomationCommand::Pause { id, revision }),
        ManageCommand::Resume { id, revision } => Ok(AutomationCommand::Resume { id, revision }),
        ManageCommand::Run { id, revision } => Ok(AutomationCommand::Run {
            id,
            revision,
            retry_run_id: None,
        }),
        ManageCommand::Cancel { id, revision } => Ok(AutomationCommand::Cancel { id, revision }),
        ManageCommand::Delete { id, revision } => Ok(AutomationCommand::Delete { id, revision }),
    }
}

fn parse_schedule(value: &Value, now: i64) -> Result<AutomationSchedule, ToolError> {
    let object = value.as_object().ok_or_else(|| invalid("schedule"))?;
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("schedule.kind"))?;
    let allowed: &[&str] = match kind {
        "after" => &["kind", "seconds"],
        "once" => &["kind", "at"],
        "interval" => &["kind", "everySeconds"],
        "daily" => &["kind", "time", "timeZone"],
        "weekly" => &["kind", "time", "timeZone", "weekdays"],
        _ => return Err(invalid("schedule.kind")),
    };
    reject_unknown(object, allowed)?;
    match kind {
        "after" => {
            let seconds = object
                .get("seconds")
                .and_then(Value::as_u64)
                .filter(|seconds| (1..=2_147_483_647).contains(seconds))
                .ok_or_else(|| invalid("schedule.seconds"))?;
            let at = (seconds as i64)
                .checked_mul(1000)
                .and_then(|millis| now.checked_add(millis))
                .ok_or_else(|| invalid("schedule.seconds"))?;
            Ok(AutomationSchedule::Once { at })
        }
        "once" => {
            let at = object
                .get("at")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("schedule.at"))?;
            let at = chrono::DateTime::parse_from_rfc3339(at)
                .map_err(|_| invalid("schedule.at"))?
                .timestamp_millis();
            Ok(AutomationSchedule::Once { at })
        }
        "interval" => {
            let every_seconds = object
                .get("everySeconds")
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("schedule.everySeconds"))?;
            Ok(AutomationSchedule::Interval { every_seconds })
        }
        "daily" => Ok(AutomationSchedule::Daily {
            time: schedule_string(object, "time")?,
            time_zone: schedule_string(object, "timeZone")?,
        }),
        "weekly" => {
            let weekdays = object
                .get("weekdays")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("schedule.weekdays"))?
                .iter()
                .map(|day| {
                    day.as_u64()
                        .filter(|day| (1..=7).contains(day))
                        .map(|day| day as u8)
                        .ok_or_else(|| invalid("schedule.weekdays"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if weekdays.is_empty() || weekdays.len() > 7 {
                return Err(invalid("schedule.weekdays"));
            }
            Ok(AutomationSchedule::Weekly {
                time: schedule_string(object, "time")?,
                time_zone: schedule_string(object, "timeZone")?,
                weekdays,
            })
        }
        _ => Err(invalid("schedule.kind")),
    }
}

fn schedule_string(object: &Map<String, Value>, key: &str) -> Result<String, ToolError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid(key))
}

fn reject_unknown(object: &Map<String, Value>, allowed: &[&str]) -> Result<(), ToolError> {
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid("command.fields"));
    }
    Ok(())
}

fn describe(
    tasks: &[Automation],
    current_file: &SessionFile,
    time_zone: &str,
    now: i64,
) -> Result<Value, ToolError> {
    let zone = time_zone.parse::<Tz>().unwrap_or(Tz::UTC);
    let local_time = Utc
        .timestamp_millis_opt(now)
        .single()
        .map(|time| {
            time.with_timezone(&zone)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    let tasks = tasks
        .iter()
        .map(|task| {
            let schedule = match &task.input.schedule {
                AutomationSchedule::Once { at } => {
                    json!({"kind": "once", "at": format_ms(*at)})
                }
                schedule => serde_json::to_value(schedule)
                    .map_err(|_| ToolError::Failed("agent.invalid_command".to_owned()))?,
            };
            Ok(json!({
                "id": task.id,
                "revision": task.revision,
                "name": task.input.name,
                "prompt": task.input.prompt,
                "enabled": task.enabled,
                "cancelledAt": task.cancelled_at.map(format_ms),
                "queued": task.queued,
                "nextRunAt": task.next_run_at.map(format_ms),
                "schedule": schedule,
                "destination": destination(task, current_file),
                "lastRun": task.runs.first(),
            }))
        })
        .collect::<Result<Vec<Value>, ToolError>>()?;
    Ok(json!({
        "timeZone": time_zone,
        "localTime": local_time,
        "tasks": tasks,
    }))
}

fn destination(task: &Automation, current_file: &SessionFile) -> &'static str {
    match &task.input.session_file {
        None => "new",
        Some(file) if file == current_file => "current",
        Some(_) => "other",
    }
}

fn format_ms(ms: i64) -> String {
    chrono::DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}

fn tool_error(error: AgentError) -> ToolError {
    match error {
        AgentError::Cancelled => ToolError::Cancelled,
        AgentError::InvalidCommand(detail) => ToolError::InvalidArguments(detail),
        other => ToolError::Failed(other.code().to_owned()),
    }
}

fn invalid(field: &str) -> ToolError {
    ToolError::InvalidArguments(field.to_owned())
}

fn parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "command": {
                "oneOf": [
                    {
                        "type": "object",
                        "properties": {"action": {"enum": ["list"]}},
                        "required": ["action"],
                        "additionalProperties": false
                    },
                    {
                        "type": "object",
                        "properties": {
                            "action": {"enum": ["create"]},
                            "name": {"type": "string", "minLength": 1, "maxLength": 120},
                            "prompt": {"type": "string", "minLength": 1, "maxLength": 8000},
                            "schedule": schedule_schema(),
                            "destination": {"enum": ["current", "new"]}
                        },
                        "required": ["action", "name", "prompt", "schedule"],
                        "additionalProperties": false
                    },
                    {
                        "type": "object",
                        "properties": {
                            "action": {"enum": ["edit"]},
                            "id": {"type": "string"},
                            "revision": {"type": "integer", "minimum": 1},
                            "name": {"type": "string", "minLength": 1, "maxLength": 120},
                            "prompt": {"type": "string", "minLength": 1, "maxLength": 8000},
                            "schedule": schedule_schema(),
                            "destination": {"enum": ["current", "new"]}
                        },
                        "required": ["action", "id", "revision", "name", "prompt", "schedule"],
                        "additionalProperties": false
                    },
                    {
                        "type": "object",
                        "properties": {
                            "action": {"enum": ["pause", "resume", "run", "cancel", "delete"]},
                            "id": {"type": "string"},
                            "revision": {"type": "integer", "minimum": 1}
                        },
                        "required": ["action", "id", "revision"],
                        "additionalProperties": false
                    }
                ]
            }
        },
        "required": ["command"],
        "additionalProperties": false
    })
}

fn schedule_schema() -> Value {
    json!({
        "oneOf": [
            {
                "type": "object",
                "properties": {
                    "kind": {"enum": ["after"]},
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 2147483647}
                },
                "required": ["kind", "seconds"],
                "additionalProperties": false
            },
            {
                "type": "object",
                "properties": {
                    "kind": {"enum": ["once"]},
                    "at": {"type": "string"}
                },
                "required": ["kind", "at"],
                "additionalProperties": false
            },
            {
                "type": "object",
                "properties": {
                    "kind": {"enum": ["interval"]},
                    "everySeconds": {"type": "integer", "minimum": 300, "maximum": 2147483647}
                },
                "required": ["kind", "everySeconds"],
                "additionalProperties": false
            },
            {
                "type": "object",
                "properties": {
                    "kind": {"enum": ["daily"]},
                    "time": {"type": "string"},
                    "timeZone": {"type": "string", "minLength": 1, "maxLength": 128}
                },
                "required": ["kind", "time", "timeZone"],
                "additionalProperties": false
            },
            {
                "type": "object",
                "properties": {
                    "kind": {"enum": ["weekly"]},
                    "time": {"type": "string"},
                    "timeZone": {"type": "string", "minLength": 1, "maxLength": 128},
                    "weekdays": {
                        "type": "array",
                        "items": {"type": "integer", "minimum": 1, "maximum": 7},
                        "minItems": 1,
                        "maxItems": 7
                    }
                },
                "required": ["kind", "time", "timeZone", "weekdays"],
                "additionalProperties": false
            }
        ]
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::contracts::{
        AgentDependencies, AgentError, AttachmentStore, AutomationRevision, AutomationSnapshot,
        AutomationStore, Clock, HostEnvironment, ImageInput, ImageReference, InternalRun,
        MentionMedia, ModelEvents, ModelResolveRequest, ModelResolver, ModelSelection, ModelStream,
        PromptResources, QuestionAnswer, QuestionRequest, QuestionSink, RemoteTeamPort,
        RemoteTeamReply, RemoteTeamRequest, RunAdmission, RunCompletion, SessionHandle,
        SessionListing, SessionRevision, SessionStore, SkillCatalog, StoredSession, TeamCatalog,
        TeamDefinition, TeamSummary, Tool, ToolProvider, ToolRequest, WorkspaceId,
    };
    use crate::runtime::{RuntimeInner, SessionOpenRequest};
    use types::RunId;

    type StoredFiles = HashMap<(String, String), (Vec<u8>, String)>;

    #[derive(Clone)]
    struct MemorySessions {
        files: Arc<Mutex<StoredFiles>>,
        revision: Arc<AtomicUsize>,
    }

    impl MemorySessions {
        fn new() -> Self {
            Self {
                files: Arc::new(Mutex::new(HashMap::new())),
                revision: Arc::new(AtomicUsize::new(1)),
            }
        }

        fn next_revision(&self) -> SessionRevision {
            SessionRevision::from_host(format!(
                "rev-{}",
                self.revision.fetch_add(1, Ordering::SeqCst)
            ))
        }
    }

    impl SessionStore for MemorySessions {
        fn list(
            &self,
            workspace: WorkspaceId,
        ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
            Box::pin(async move {
                let files = self.files.lock().unwrap();
                Ok(files
                    .iter()
                    .filter(|((root, _), _)| root == workspace.as_str())
                    .filter_map(|((_, file), (bytes, revision))| {
                        let file = SessionFile::parse(file).ok()?;
                        Some(SessionListing::new(
                            file,
                            SessionRevision::from_host(revision.clone()),
                            0,
                            bytes.len() as u64,
                        ))
                    })
                    .collect())
            })
        }

        fn load(
            &self,
            workspace: WorkspaceId,
            file: SessionFile,
        ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
            Box::pin(async move {
                let files = self.files.lock().unwrap();
                let (bytes, revision) = files
                    .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
                    .cloned()
                    .ok_or(AgentError::SessionNotFound)?;
                Ok(StoredSession {
                    bytes,
                    revision: SessionRevision::from_host(revision),
                })
            })
        }

        fn create(
            &self,
            workspace: WorkspaceId,
            file: SessionFile,
            bytes: Vec<u8>,
        ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
            let revision = self.next_revision();
            Box::pin(async move {
                let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
                let mut files = self.files.lock().unwrap();
                if files.contains_key(&key) {
                    return Err(AgentError::SessionWriteConflict);
                }
                files.insert(key, (bytes, revision.as_str().to_owned()));
                Ok(revision)
            })
        }

        fn replace(
            &self,
            workspace: WorkspaceId,
            file: SessionFile,
            expected: SessionRevision,
            bytes: Vec<u8>,
        ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
            let revision = self.next_revision();
            Box::pin(async move {
                let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
                let mut files = self.files.lock().unwrap();
                let Some((stored, current)) = files.get_mut(&key) else {
                    return Err(AgentError::SessionNotFound);
                };
                if current != expected.as_str() {
                    return Err(AgentError::SessionWriteConflict);
                }
                *stored = bytes;
                *current = revision.as_str().to_owned();
                Ok(revision)
            })
        }
    }

    #[derive(Clone)]
    struct MemoryAutomations {
        stored: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
        workspace: WorkspaceId,
    }

    impl MemoryAutomations {
        fn new(workspace: WorkspaceId) -> Self {
            Self {
                stored: Arc::new(Mutex::new((None, 0))),
                workspace,
            }
        }

        fn value(&self) -> Value {
            let bytes = self.stored.lock().unwrap().0.clone().unwrap_or_default();
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        }
    }

    struct Lease {
        stored: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
    }

    impl AutomationStore for MemoryAutomations {
        fn claim_scheduler(
            &self,
        ) -> futures::future::BoxFuture<
            '_,
            Result<Box<dyn crate::contracts::AutomationLease>, AgentError>,
        > {
            let stored = self.stored.clone();
            Box::pin(async move {
                Ok(Box::new(Lease { stored }) as Box<dyn crate::contracts::AutomationLease>)
            })
        }

        fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
            let stored = self.stored.clone();
            Box::pin(async move {
                let (bytes, revision) = stored.lock().unwrap().clone();
                Ok(AutomationSnapshot {
                    bytes,
                    revision: AutomationRevision::from_host(revision.to_string()),
                })
            })
        }

        fn workspace_for_directory(
            &self,
            directory: &str,
        ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
            let matches = directory == self.workspace.as_str();
            let workspace = self.workspace.clone();
            Box::pin(async move { Ok(matches.then_some(workspace)) })
        }
    }

    impl crate::contracts::AutomationLease for Lease {
        fn replace<'lease>(
            &'lease self,
            expected: &'lease AutomationRevision,
            bytes: &'lease [u8],
        ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
            Box::pin(async move {
                let mut stored = self.stored.lock().unwrap();
                if stored.1.to_string() != expected.as_str() {
                    return Err(AgentError::AutomationConflict);
                }
                stored.0 = Some(bytes.to_vec());
                stored.1 += 1;
                Ok(AutomationRevision::from_host(stored.1.to_string()))
            })
        }
    }

    struct EmptyAttachments;

    impl AttachmentStore for EmptyAttachments {
        fn snapshot_media(
            &self,
            _workspace: WorkspaceId,
            source: MentionMedia,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
            Box::pin(async move { Ok(source) })
        }

        fn read(
            &self,
            _workspace: WorkspaceId,
            _reference: ImageReference,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
            Box::pin(async { Err(AgentError::AttachmentInvalid) })
        }

        fn publish(
            &self,
            _workspace: WorkspaceId,
            _image: ImageInput,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
            Box::pin(async { Err(AgentError::AttachmentInvalid) })
        }
    }

    struct EmptyQuestions;

    impl QuestionSink for EmptyQuestions {
        fn ask(
            &self,
            _request: QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
            Box::pin(async { Err(AgentError::QuestionInvalid) })
        }
    }

    struct EmptySkills;

    impl SkillCatalog for EmptySkills {
        fn load(
            &self,
            _workspace: WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
            Box::pin(async { Ok(PromptResources::default()) })
        }
    }

    struct EmptyTeams;

    impl TeamCatalog for EmptyTeams {
        fn list(
            &self,
            _workspace: WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn load(
            &self,
            _workspace: WorkspaceId,
            _team_id: String,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
            Box::pin(async { Ok(TeamDefinition::default()) })
        }

        fn write_resource(
            &self,
            _workspace: WorkspaceId,
            _team_id: String,
            _path: String,
            _content: String,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct FixedResolver;

    impl ModelResolver for FixedResolver {
        fn resolve<'a>(
            &'a self,
            _request: ModelResolveRequest,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
            Box::pin(async { Ok(selection()) })
        }
    }

    struct EmptyRemoteTeams;

    impl RemoteTeamPort for EmptyRemoteTeams {
        fn send<'a>(
            &'a self,
            _request: RemoteTeamRequest,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
            Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
        }
    }

    struct EmptyTools;

    impl ToolProvider for EmptyTools {
        fn tools<'a>(
            &'a self,
            _request: ToolRequest,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct EmptyAdmission;

    impl RunAdmission for EmptyAdmission {
        fn bind(
            &self,
            _run: InternalRun,
            _completion: RunCompletion,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct WaitingModel;

    impl ModelStream for WaitingModel {
        fn stream(
            &self,
            _selection: ModelSelection,
            _request: providers::TextRequest,
            cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
            Box::pin(async move {
                cancel.cancelled().await;
                Err(providers::ProviderError::Cancelled)
            })
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn wall_time_ms(&self) -> i64 {
            1_767_225_600_000
        }

        fn sleep(
            &self,
            _duration: std::time::Duration,
            _cancel: types::CancellationToken,
        ) -> futures::future::BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    fn selection() -> ModelSelection {
        ModelSelection::new(
            "provider",
            providers::Protocol::OpenAiCompletions,
            "model",
            100_000,
            4_096,
        )
        .with_thinking(providers::ThinkingLevel::Low)
        .with_connection_revision("connection-1")
    }

    fn runtime(
        workspace: &WorkspaceId,
    ) -> (Arc<RuntimeInner>, Arc<MemoryAutomations>, Arc<MemorySessions>) {
        let automations = Arc::new(MemoryAutomations::new(workspace.clone()));
        let sessions = Arc::new(MemorySessions::new());
        let dependencies = AgentDependencies::new(
            Arc::new(WaitingModel),
            Arc::new(FixedResolver),
            sessions.clone(),
            Arc::new(EmptyAttachments),
            Arc::new(EmptyQuestions),
            Arc::new(EmptySkills),
            Arc::new(EmptyTeams),
            Arc::new(EmptyRemoteTeams),
            Arc::new(EmptyAdmission),
            automations.clone(),
            Arc::new(FixedClock),
            Arc::new(EmptyTools),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        });
        let inner = Arc::new(RuntimeInner {
            dependencies,
            sessions: Mutex::new(HashMap::new()),
            runs: Mutex::new(HashMap::new()),
            automation: Mutex::new(Default::default()),
            command_sessions: crate::codex_tools::command_sessions(),
            sandboxed_auto_approve: Default::default(),
            finalizing_subagents: Mutex::new(std::collections::HashSet::new()),
        });
        (inner, automations, sessions)
    }

    async fn open(
        inner: &Arc<RuntimeInner>,
        workspace: &WorkspaceId,
        sessions: &MemorySessions,
    ) -> (SessionHandle, ToolContext) {
        let file = SessionFile::new();
        let header = json!({
            "format": "openflow-session",
            "version": 1,
            "id": uuid::Uuid::new_v4().to_string(),
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": workspace.as_str(),
        });
        sessions.files.lock().unwrap().insert(
            (
                workspace.as_str().to_owned(),
                file.as_str().to_owned(),
            ),
            (format!("{header}\n").into_bytes(), "rev-0".to_owned()),
        );
        let session = inner
            .clone()
            .open_session(workspace.clone(), SessionOpenRequest::Existing(file))
            .await
            .unwrap();
        let context = ToolContext::new(
            RunId::new(),
            session.clone(),
            types::CancellationToken::new(),
            Arc::new(EmptyQuestions),
        );
        (session, context)
    }

    async fn execute(
        tool: &ManageAutomationTool,
        context: &ToolContext,
        command: Value,
    ) -> Result<ToolOutput, ToolError> {
        tool.execute(
            ToolInvocation {
                call_id: "call-1".to_owned(),
                name: "manageAutomation".to_owned(),
                arguments: json!({"command": command}),
            },
            context.clone(),
        )
        .await
    }

    fn output(output: &ToolOutput) -> Value {
        serde_json::from_str(&output.text_content()).unwrap()
    }

    async fn wait_running(automations: &MemoryAutomations) {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let value = automations.value();
                let running = value
                    .get(0)
                    .and_then(|record| record.get("task"))
                    .and_then(|task| task.get("runs"))
                    .and_then(Value::as_array)
                    .and_then(|runs| runs.first())
                    .and_then(|run| run.get("status"))
                    .and_then(Value::as_str)
                    == Some("running");
                if running {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn manage_automation_actions_cover_schedule_destination_and_conflicts() {
        let workspace = WorkspaceId::parse("/tmp/agent-manage-automation").unwrap();
        let (inner, automations, sessions) = runtime(&workspace);
        crate::automation::start(inner.clone()).await.unwrap();
        let (session, context) = open(&inner, &workspace, &sessions).await;
        let tool = ManageAutomationTool {
            inner: Arc::downgrade(&inner),
            selection: selection(),
        };

        let listed = output(
            &execute(&tool, &context, json!({"action": "list"}))
                .await
                .unwrap(),
        );
        assert_eq!(listed["timeZone"].as_str(), Some("UTC"));
        assert!(
            listed["localTime"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );
        assert_eq!(listed["tasks"].as_array().unwrap().len(), 0);

        let created = output(
            &execute(
                &tool,
                &context,
                json!({
                    "action": "create",
                    "name": "Reminder",
                    "prompt": "ping",
                    "schedule": {"kind": "after", "seconds": 600},
                    "destination": "current"
                }),
            )
            .await
            .unwrap(),
        );
        assert_eq!(created["tasks"][0]["destination"].as_str(), Some("current"));
        assert_eq!(created["tasks"][0]["name"].as_str(), Some("Reminder"));
        assert_eq!(
            created["tasks"][0]["schedule"]["at"].as_str(),
            Some(format_ms(FixedClock.wall_time_ms() + 600_000).as_str())
        );
        let stored = automations.value();
        assert_eq!(
            stored[0]["task"]["sessionFile"].as_str(),
            Some(session.file().as_str())
        );
        let id = created["tasks"][0]["id"].as_str().unwrap().to_owned();
        let mut revision = created["tasks"][0]["revision"].as_u64().unwrap();

        let edited = output(
            &execute(
                &tool,
                &context,
                json!({
                    "action": "edit",
                    "id": id,
                    "revision": revision,
                    "name": "Edited",
                    "prompt": "ping again",
                    "schedule": {"kind": "once", "at": "2026-12-08T09:00:00+08:00"}
                }),
            )
            .await
            .unwrap(),
        );
        assert_eq!(edited["tasks"][0]["name"].as_str(), Some("Edited"));
        assert_eq!(edited["tasks"][0]["destination"].as_str(), Some("current"));
        assert_eq!(
            edited["tasks"][0]["schedule"]["at"].as_str(),
            Some("2026-12-08T01:00:00.000Z")
        );
        revision = edited["tasks"][0]["revision"].as_u64().unwrap();

        let conflict = execute(
            &tool,
            &context,
            json!({
                "action": "pause",
                "id": id,
                "revision": revision + 100
            }),
        )
        .await;
        assert!(
            matches!(conflict, Err(ToolError::Failed(code)) if code == "agent.automation_conflict")
        );

        let paused = output(
            &execute(
                &tool,
                &context,
                json!({"action": "pause", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert_eq!(paused["tasks"][0]["enabled"].as_bool(), Some(false));
        revision = paused["tasks"][0]["revision"].as_u64().unwrap();

        let resumed = output(
            &execute(
                &tool,
                &context,
                json!({"action": "resume", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert_eq!(resumed["tasks"][0]["enabled"].as_bool(), Some(true));
        revision = resumed["tasks"][0]["revision"].as_u64().unwrap();

        let cancelled = output(
            &execute(
                &tool,
                &context,
                json!({"action": "cancel", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert!(cancelled["tasks"][0]["cancelledAt"].is_string());
        revision = cancelled["tasks"][0]["revision"].as_u64().unwrap();

        let deleted = output(
            &execute(
                &tool,
                &context,
                json!({"action": "delete", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert_eq!(deleted["tasks"].as_array().unwrap().len(), 0);

        let independent = output(
            &execute(
                &tool,
                &context,
                json!({
                    "action": "create",
                    "name": "Independent",
                    "prompt": "work",
                    "schedule": {"kind": "interval", "everySeconds": 300},
                    "destination": "new"
                }),
            )
            .await
            .unwrap(),
        );
        assert_eq!(independent["tasks"][0]["destination"].as_str(), Some("new"));
        let stored = automations.value();
        assert!(stored[0]["task"]["sessionFile"].as_str().is_none());

        let planned = execute(
            &tool,
            &context.clone().with_plan_active(true),
            json!({
                "action": "create",
                "name": "Blocked",
                "prompt": "work",
                "schedule": {"kind": "interval", "everySeconds": 300}
            }),
        )
        .await;
        assert!(matches!(planned, Err(ToolError::Denied(_))));
        let listed = execute(
            &tool,
            &context.clone().with_plan_active(true),
            json!({"action": "list"}),
        )
        .await;
        assert!(listed.is_ok());
        crate::automation::stop(inner, std::time::Duration::from_secs(2))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn manage_automation_run_and_cancel_propagate_to_the_active_run() {
        let workspace = WorkspaceId::parse("/tmp/agent-manage-automation-run").unwrap();
        let (inner, automations, sessions) = runtime(&workspace);
        crate::automation::start(inner.clone()).await.unwrap();
        let (_, context) = open(&inner, &workspace, &sessions).await;
        let tool = ManageAutomationTool {
            inner: Arc::downgrade(&inner),
            selection: selection(),
        };
        let created = output(
            &execute(
                &tool,
                &context,
                json!({
                    "action": "create",
                    "name": "Run",
                    "prompt": "work",
                    "schedule": {"kind": "interval", "everySeconds": 300}
                }),
            )
            .await
            .unwrap(),
        );
        let id = created["tasks"][0]["id"].as_str().unwrap().to_owned();
        let revision = created["tasks"][0]["revision"].as_u64().unwrap();
        let queued = output(
            &execute(
                &tool,
                &context,
                json!({"action": "run", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert_eq!(queued["tasks"][0]["queued"].as_bool(), Some(true));
        let revision = queued["tasks"][0]["revision"].as_u64().unwrap();
        wait_running(&automations).await;
        let cancelled = output(
            &execute(
                &tool,
                &context,
                json!({"action": "cancel", "id": id, "revision": revision}),
            )
            .await
            .unwrap(),
        );
        assert!(cancelled["tasks"][0]["cancelledAt"].is_string());
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let value = automations.value();
                let status = value[0]["task"]["runs"][0]["status"].as_str();
                if status == Some("cancelled") {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        crate::automation::stop(inner, std::time::Duration::from_secs(2))
            .await
            .unwrap();
    }
}
