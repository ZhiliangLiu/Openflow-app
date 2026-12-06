use std::sync::Arc;
use std::time::Duration;

use crate::contracts::{
    AgentError, Automation, AutomationCommand, AutomationLease, AutomationRevision, AutomationRun,
    AutomationRunStatus, AutomationSchedule, AutomationSource, ModelSelection, RunOptions,
    UserMessage, WorkspaceId,
};
use crate::runtime::RuntimeInner;
use crate::schedule::{AutomationDocument, StoredAutomation, next_schedule_at, validate_input};

#[derive(Default)]
pub(crate) struct AutomationManager {
    lease: Option<Box<dyn AutomationLease>>,
    document: Option<AutomationDocument>,
    revision: Option<AutomationRevision>,
    started: bool,
    stop: Option<types::CancellationToken>,
    active: Option<types::RunId>,
}

pub(crate) async fn start(inner: Arc<RuntimeInner>) -> Result<(), AgentError> {
    {
        let manager = inner.automation.lock().expect("agent automation lock");
        if manager.started {
            return Ok(());
        }
    }
    let lease = inner.dependencies.automations.claim_scheduler().await?;
    let snapshot = inner.dependencies.automations.load().await?;
    let mut document = match snapshot.bytes {
        Some(bytes) => AutomationDocument::parse(&bytes)?,
        None => AutomationDocument::default(),
    };
    let mut revision = snapshot.revision;
    let mut changed = false;
    for record in &mut document.records {
        if let Some(run) = record.task.runs.first_mut()
            && run.status == AutomationRunStatus::Running
        {
            run.status = if record.task.cancelled_at.is_some() {
                AutomationRunStatus::Cancelled
            } else {
                AutomationRunStatus::Interrupted
            };
            run.finished_at = Some(inner.dependencies.clock.wall_time_ms());
            changed = true;
        }
    }
    if changed {
        let bytes = document.encode()?;
        revision = lease.replace(&revision, &bytes).await?;
    }
    let mut manager = inner.automation.lock().expect("agent automation lock");
    manager.lease = Some(lease);
    manager.document = Some(document);
    manager.revision = Some(revision);
    manager.started = true;
    manager.stop = Some(types::CancellationToken::new());
    manager.active = None;
    drop(manager);
    let scheduler_inner = inner.clone();
    tokio::spawn(async move {
        scheduler_loop(scheduler_inner).await;
    });
    Ok(())
}

pub(crate) async fn stop(inner: Arc<RuntimeInner>, timeout: Duration) -> Result<(), AgentError> {
    let (stop, active) = {
        let mut manager = inner.automation.lock().expect("agent automation lock");
        if !manager.started {
            return Ok(());
        }
        manager.started = false;
        (manager.stop.take(), manager.active.clone())
    };
    if let Some(stop) = stop {
        stop.cancel();
    }
    if let Some(active) = active {
        let control = inner
            .runs
            .lock()
            .expect("agent runs lock")
            .get(&active)
            .cloned();
        if let Some(control) = control {
            control.cancel();
            if tokio::time::timeout(timeout, control.completion())
                .await
                .is_err()
            {
                return Err(AgentError::ShutdownTimeout);
            }
        }
    }
    let mut manager = inner.automation.lock().expect("agent automation lock");
    manager.lease = None;
    manager.document = None;
    manager.revision = None;
    manager.active = None;
    logging::info!("agent automation scheduler stopped");
    Ok(())
}

pub(crate) async fn list(
    inner: Arc<RuntimeInner>,
    workspace: WorkspaceId,
) -> Result<Vec<Automation>, AgentError> {
    let document = current_document(&inner).await?;
    let mut result = Vec::new();
    for record in &document.records {
        let owner = inner
            .dependencies
            .automations
            .workspace_for_directory(&record.directory)
            .await?;
        if owner.as_ref() == Some(&workspace) {
            let mut task = record.task.clone();
            task.queued = record.manual.unwrap_or(false);
            result.push(task);
        }
    }
    Ok(result)
}

pub(crate) async fn update(
    inner: Arc<RuntimeInner>,
    workspace: WorkspaceId,
    command: AutomationCommand,
) -> Result<Vec<Automation>, AgentError> {
    let Some((mut document, revision, lease)) = take_manager(&inner) else {
        return Err(AgentError::AutomationUnavailable);
    };
    let now = inner.dependencies.clock.wall_time_ms();
    let directory = workspace.as_str().to_owned();
    if let Err(error) = apply_command(&mut document, &directory, command, now) {
        restore_manager(&inner, document, revision, lease);
        return Err(error);
    }
    let bytes = match document.encode() {
        Ok(bytes) => bytes,
        Err(error) => {
            restore_manager(&inner, document, revision, lease);
            return Err(error);
        }
    };
    let next_revision = match lease.replace(&revision, &bytes).await {
        Ok(revision) => revision,
        Err(error) => {
            restore_manager(&inner, document, revision, lease);
            return Err(error);
        }
    };
    restore_manager(&inner, document.clone(), next_revision, lease);
    let mut result = Vec::new();
    for record in &document.records {
        let owner = inner
            .dependencies
            .automations
            .workspace_for_directory(&record.directory)
            .await?;
        if owner.as_ref() == Some(&workspace) {
            let mut task = record.task.clone();
            task.queued = record.manual.unwrap_or(false);
            result.push(task);
        }
    }
    Ok(result)
}

async fn current_document(inner: &Arc<RuntimeInner>) -> Result<AutomationDocument, AgentError> {
    {
        let manager = inner.automation.lock().expect("agent automation lock");
        if let Some(document) = &manager.document {
            return Ok(document.clone());
        }
    }
    let snapshot = inner.dependencies.automations.load().await?;
    match snapshot.bytes {
        Some(bytes) => AutomationDocument::parse(&bytes),
        None => Ok(AutomationDocument::default()),
    }
}

fn apply_command(
    document: &mut AutomationDocument,
    directory: &str,
    command: AutomationCommand,
    now: i64,
) -> Result<(), AgentError> {
    let existing_id = match &command {
        AutomationCommand::Save { id, .. } => id.clone(),
        AutomationCommand::Run { id, .. }
        | AutomationCommand::Pause { id, .. }
        | AutomationCommand::Resume { id, .. }
        | AutomationCommand::Cancel { id, .. }
        | AutomationCommand::Delete { id, .. } => Some(id.clone()),
    };
    let existing = existing_id
        .as_deref()
        .and_then(|id| document.find(id))
        .filter(|record| record.directory == directory)
        .cloned();
    if let Some(_id) = &existing_id {
        if existing.is_none() {
            return Err(AgentError::AutomationConflict);
        }
        if let Some(revision) = command_revision(&command)
            && existing.as_ref().map(|record| record.task.revision) != Some(revision)
        {
            return Err(AgentError::AutomationConflict);
        }
    }
    match command {
        AutomationCommand::Save {
            id,
            revision,
            input,
        } => {
            if id.is_some() != revision.is_some() {
                return Err(AgentError::InvalidCommand("automation".to_owned()));
            }
            validate_input(&input)?;
            let Some(next_run_at) = next_schedule_at(
                &input.schedule,
                now,
                existing
                    .as_ref()
                    .map(|record| record.task.created_at)
                    .unwrap_or(now),
            )?
            else {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            };
            if let Some(existing) = existing {
                if let Some(record) = document.find_mut(&existing.task.id) {
                    let created_at = record.task.created_at;
                    let enabled = record.task.enabled || input.schedule.is_once_before(now);
                    record.task = Automation {
                        id: existing.task.id.clone(),
                        revision: existing.task.revision + 1,
                        input,
                        enabled,
                        created_at,
                        next_run_at: if enabled { Some(next_run_at) } else { None },
                        cancelled_at: None,
                        runs: existing.task.runs.clone(),
                        queued: existing.manual.unwrap_or(false),
                        extra: existing.task.extra.clone(),
                    };
                }
            } else {
                let task = Automation {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 1,
                    input,
                    enabled: true,
                    created_at: now,
                    next_run_at: Some(next_run_at),
                    cancelled_at: None,
                    runs: Vec::new(),
                    queued: false,
                    extra: Default::default(),
                };
                document.records.push(StoredAutomation {
                    directory: directory.to_owned(),
                    task,
                    manual: None,
                    extra: Default::default(),
                });
            }
        }
        AutomationCommand::Run {
            id,
            revision,
            retry_run_id,
        } => {
            let Some(record) = document.find_mut(&id) else {
                return Err(AgentError::AutomationConflict);
            };
            if record.task.revision != revision {
                return Err(AgentError::AutomationConflict);
            }
            let conflict = match record.task.runs.first() {
                Some(run) => {
                    run.status == AutomationRunStatus::Running
                        || retry_run_id.as_ref().is_some_and(|retry| {
                            run.id != *retry
                                || !matches!(
                                    run.status,
                                    AutomationRunStatus::Failed | AutomationRunStatus::Interrupted
                                )
                        })
                }
                None => retry_run_id.is_some(),
            };
            if conflict {
                return Err(AgentError::AutomationConflict);
            }
            record.manual = Some(true);
            record.task.revision += 1;
        }
        AutomationCommand::Pause { id, revision } => {
            let Some(record) = document.find_mut(&id) else {
                return Err(AgentError::AutomationConflict);
            };
            if record.task.revision != revision {
                return Err(AgentError::AutomationConflict);
            }
            record.task.enabled = false;
            record.task.next_run_at = None;
            record.task.revision += 1;
        }
        AutomationCommand::Resume { id, revision } => {
            let Some(record) = document.find_mut(&id) else {
                return Err(AgentError::AutomationConflict);
            };
            if record.task.revision != revision {
                return Err(AgentError::AutomationConflict);
            }
            let Some(next_run_at) =
                next_schedule_at(&record.task.input.schedule, now, record.task.created_at)?
            else {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            };
            record.task.enabled = true;
            record.task.next_run_at = Some(next_run_at);
            record.task.cancelled_at = None;
            record.task.revision += 1;
        }
        AutomationCommand::Cancel { id, revision } => {
            let Some(record) = document.find_mut(&id) else {
                return Err(AgentError::AutomationConflict);
            };
            if record.task.revision != revision {
                return Err(AgentError::AutomationConflict);
            }
            record.task.enabled = false;
            record.task.next_run_at = None;
            record.task.cancelled_at = Some(now);
            record.task.revision += 1;
            record.manual = None;
        }
        AutomationCommand::Delete { id, revision } => {
            let Some(record) = document.find(&id) else {
                return Err(AgentError::AutomationConflict);
            };
            if record.task.revision != revision {
                return Err(AgentError::AutomationConflict);
            }
            if record
                .task
                .runs
                .first()
                .is_some_and(|run| run.status == AutomationRunStatus::Running)
            {
                return Err(AgentError::AutomationConflict);
            }
            document.remove(&id);
        }
    }
    Ok(())
}

fn command_revision(command: &AutomationCommand) -> Option<u64> {
    match command {
        AutomationCommand::Save { revision, .. } => *revision,
        AutomationCommand::Run { revision, .. }
        | AutomationCommand::Pause { revision, .. }
        | AutomationCommand::Resume { revision, .. }
        | AutomationCommand::Cancel { revision, .. }
        | AutomationCommand::Delete { revision, .. } => Some(*revision),
    }
}

impl AutomationSchedule {
    fn is_once_before(&self, now: i64) -> bool {
        matches!(self, Self::Once { at } if *at <= now)
    }

    fn kind_supports_next(&self) -> bool {
        !matches!(self, Self::Once { .. })
    }
}

async fn scheduler_loop(inner: Arc<RuntimeInner>) {
    loop {
        let (stop, wake) = {
            let manager = inner.automation.lock().expect("agent automation lock");
            if !manager.started {
                return;
            }
            let Some(stop) = manager.stop.clone() else {
                return;
            };
            let now = inner.dependencies.clock.wall_time_ms();
            let next = manager
                .document
                .as_ref()
                .and_then(|document| {
                    document
                        .records
                        .iter()
                        .map(|record| {
                            if record.manual == Some(true) {
                                now
                            } else {
                                record.task.next_run_at.unwrap_or(i64::MAX)
                            }
                        })
                        .min()
                })
                .unwrap_or(i64::MAX);
            let wait = if next == i64::MAX {
                60_000
            } else {
                (next - now).clamp(0, 60_000)
            };
            (stop, wait)
        };
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = inner.dependencies.clock.sleep(Duration::from_millis(wake as u64), stop.clone()) => {}
        }
        dispatch_due(inner.clone()).await;
    }
}

async fn dispatch_due(inner: Arc<RuntimeInner>) {
    let Some((workspace, record)) = next_due(&inner).await else {
        return;
    };
    let Some((mut document, mut revision, lease)) = take_manager(&inner) else {
        return;
    };
    if !inner
        .automation
        .lock()
        .expect("agent automation lock")
        .started
    {
        restore_manager(&inner, document, revision, lease);
        return;
    }
    let now = inner.dependencies.clock.wall_time_ms();
    let task = record.task.clone();
    let manual = record.manual == Some(true);
    let handle = match inner
        .clone()
        .open_session(workspace.clone(), task.input.session_file.clone())
        .await
    {
        Ok(handle) => handle,
        Err(_) => {
            restore_manager(&inner, document, revision, lease);
            return;
        }
    };
    let run = run_started(now, Some(handle.file().clone()));
    if let Some(record) = document
        .records
        .iter_mut()
        .find(|item| item.task.id == task.id)
    {
        let scheduled = !manual && record.task.next_run_at.is_some_and(|next| next <= now);
        let next_run_at = if scheduled {
            next_schedule_at(&record.task.input.schedule, now, record.task.created_at)
                .ok()
                .flatten()
        } else {
            record.task.next_run_at
        };
        record.manual = None;
        record.task.enabled = record.task.enabled && next_run_at.is_some();
        record.task.next_run_at = if record.task.enabled {
            next_run_at
        } else {
            None
        };
        record.task.runs.insert(0, run.clone());
        record.task.runs.truncate(30);
    }
    let bytes = match document.encode() {
        Ok(bytes) => bytes,
        Err(_) => {
            restore_manager(&inner, document, revision, lease);
            return;
        }
    };
    revision = match lease.replace(&revision, &bytes).await {
        Ok(revision) => revision,
        Err(_) => {
            restore_manager(&inner, document, revision, lease);
            return;
        }
    };
    let Some(state) = inner.session_state(&handle) else {
        restore_manager(&inner, document, revision, lease);
        return;
    };
    let Some(task_run_id) = types::RunId::parse(&run.id).ok() else {
        restore_manager(&inner, document, revision, lease);
        return;
    };
    let internal = crate::contracts::InternalRun {
        run_id: task_run_id,
        workspace: workspace.clone(),
        session: handle.clone(),
        source: crate::contracts::RunSource::Automation {
            task_id: task.id.clone(),
            run_id: run.id.clone(),
        },
    };
    let message = automation_message(&task).with_automation(automation_source(&task, &run.id));
    let options = run_options(&task);
    let run_handle = match inner.prepare(
        state,
        internal,
        message,
        options,
        crate::runtime::RunKind::Chat,
    ) {
        Ok(handle) => handle,
        Err(_) => {
            finish_record(
                &mut document,
                &task.id,
                &run.id,
                now,
                &crate::contracts::RunOutcome::Failed(AgentError::RunFailed),
            );
            persist_document(&inner, &mut document, &mut revision, lease.as_ref()).await;
            restore_manager(&inner, document, revision, lease);
            return;
        }
    };
    inner
        .automation
        .lock()
        .expect("agent automation lock")
        .active = Some(run_handle.id().clone());
    if run_handle.start().is_err() {
        inner
            .automation
            .lock()
            .expect("agent automation lock")
            .active = None;
        let outcome = run_handle.completion().await;
        finish_record(&mut document, &task.id, &run.id, now, &outcome);
        persist_document(&inner, &mut document, &mut revision, lease.as_ref()).await;
        restore_manager(&inner, document, revision, lease);
        return;
    }
    let outcome = run_handle.completion().await;
    inner
        .automation
        .lock()
        .expect("agent automation lock")
        .active = None;
    finish_record(&mut document, &task.id, &run.id, now, &outcome);
    persist_document(&inner, &mut document, &mut revision, lease.as_ref()).await;
    restore_manager(&inner, document, revision, lease);
}

fn finish_record(
    document: &mut AutomationDocument,
    task_id: &str,
    run_id: &str,
    finished_at: i64,
    outcome: &crate::contracts::RunOutcome,
) {
    let Some(record) = document
        .records
        .iter_mut()
        .find(|record| record.task.id == task_id)
    else {
        return;
    };
    if let Some(run) = record.task.runs.iter_mut().find(|run| run.id == run_id) {
        run.status = automation_record_status(outcome);
        run.finished_at = Some(finished_at);
        run.error = run_error(outcome);
    }
    let next = if record.task.enabled
        && record.task.input.schedule.kind_supports_next()
        && record
            .task
            .next_run_at
            .is_some_and(|next| next <= finished_at)
    {
        next_schedule_at(
            &record.task.input.schedule,
            finished_at,
            record.task.created_at,
        )
        .ok()
        .flatten()
    } else {
        record.task.next_run_at
    };
    record.task.enabled = record.task.enabled && next.is_some();
    record.task.next_run_at = if record.task.enabled { next } else { None };
}

async fn persist_document(
    inner: &Arc<RuntimeInner>,
    document: &mut AutomationDocument,
    revision: &mut AutomationRevision,
    lease: &dyn AutomationLease,
) {
    let Ok(bytes) = document.encode() else {
        return;
    };
    if let Ok(next) = lease.replace(revision, &bytes).await {
        *revision = next;
    }
    let _ = inner;
}

fn take_manager(
    inner: &Arc<RuntimeInner>,
) -> Option<(
    AutomationDocument,
    AutomationRevision,
    Box<dyn AutomationLease>,
)> {
    let mut manager = inner.automation.lock().expect("agent automation lock");
    if !manager.started {
        return None;
    }
    let document = manager.document.take()?;
    let revision = manager.revision.take()?;
    let lease = manager.lease.take()?;
    Some((document, revision, lease))
}

fn restore_manager(
    inner: &Arc<RuntimeInner>,
    document: AutomationDocument,
    revision: AutomationRevision,
    lease: Box<dyn AutomationLease>,
) {
    let mut manager = inner.automation.lock().expect("agent automation lock");
    manager.document = Some(document);
    manager.revision = Some(revision);
    manager.lease = Some(lease);
}

async fn next_due(inner: &Arc<RuntimeInner>) -> Option<(WorkspaceId, StoredAutomation)> {
    let record = {
        let manager = inner.automation.lock().expect("agent automation lock");
        let document = manager.document.as_ref()?;
        let now = inner.dependencies.clock.wall_time_ms();
        document
            .records
            .iter()
            .find(|record| {
                if record.task.cancelled_at.is_some() {
                    return false;
                }
                if record
                    .task
                    .runs
                    .first()
                    .is_some_and(|run| run.status == AutomationRunStatus::Running)
                {
                    return false;
                }
                record.manual == Some(true)
                    || record.task.next_run_at.is_some_and(|next| next <= now)
            })
            .cloned()?
    };
    let workspace = inner
        .dependencies
        .automations
        .workspace_for_directory(&record.directory)
        .await
        .ok()??;
    Some((workspace, record))
}

pub(crate) fn automation_source(task: &Automation, run_id: &str) -> AutomationSource {
    AutomationSource {
        task_id: task.id.clone(),
        run_id: run_id.to_owned(),
        name: task.input.name.clone(),
    }
}

pub(crate) fn run_options(task: &Automation) -> RunOptions {
    RunOptions::new(
        ModelSelection::new(
            task.input.provider_id.clone(),
            task.input
                .protocol
                .unwrap_or(providers::Protocol::OpenAiCompletions),
            task.input.model_id.clone(),
            262_144,
            32_768,
        )
        .with_thinking(
            task.input
                .thinking_level
                .unwrap_or(providers::ThinkingLevel::Off),
        ),
    )
}

pub(crate) fn automation_message(task: &Automation) -> UserMessage {
    UserMessage::new(task.input.prompt.clone())
}

pub(crate) fn automation_record_status(
    outcome: &crate::contracts::RunOutcome,
) -> AutomationRunStatus {
    match outcome {
        crate::contracts::RunOutcome::Completed => AutomationRunStatus::Completed,
        crate::contracts::RunOutcome::Cancelled => AutomationRunStatus::Cancelled,
        crate::contracts::RunOutcome::Failed(_) | crate::contracts::RunOutcome::Limited(_) => {
            AutomationRunStatus::Failed
        }
        crate::contracts::RunOutcome::ResultUnknown(_)
        | crate::contracts::RunOutcome::Interrupted => AutomationRunStatus::Interrupted,
    }
}

pub(crate) fn run_error(outcome: &crate::contracts::RunOutcome) -> Option<String> {
    match outcome {
        crate::contracts::RunOutcome::Failed(error)
        | crate::contracts::RunOutcome::Limited(error)
        | crate::contracts::RunOutcome::ResultUnknown(error) => Some(error.code().to_owned()),
        _ => None,
    }
}

pub(crate) fn run_started(
    now: i64,
    session_file: Option<crate::contracts::SessionFile>,
) -> AutomationRun {
    AutomationRun {
        id: uuid::Uuid::new_v4().to_string(),
        started_at: now,
        finished_at: None,
        session_file,
        status: AutomationRunStatus::Running,
        error: None,
        extra: Default::default(),
    }
}
