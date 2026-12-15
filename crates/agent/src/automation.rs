use std::collections::HashMap;
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use tokio::task::JoinHandle;

use logging::Instrument;

use crate::contracts::{
    AgentError, Automation, AutomationCommand, AutomationLease, AutomationRevision, AutomationRun,
    AutomationRunStatus, AutomationSource, InternalRun, ModelResolveRequest, ModelSelection,
    RunOptions, RunOutcome, RunSource, SessionFile, UserMessage, WorkspaceId,
};
use crate::runtime::{RunAdmissionMode, RunKind, RuntimeInner, SessionKey, SessionOpenRequest};
use crate::schedule::{AutomationDocument, StoredAutomation, next_schedule_at, validate_input};
use crate::session::SessionDocument;

const RETRY_BUSY_MS: i64 = 3_000;
const BACKOFF_START_MS: u64 = 1_000;
const BACKOFF_MAX_MS: u64 = 30_000;
const RUNS_KEPT: usize = 30;
const WRITE_ATTEMPTS: usize = 3;

#[derive(Default)]
pub(crate) struct AutomationManager {
    lease: Option<Arc<dyn AutomationLease>>,
    document: Option<AutomationDocument>,
    revision: Option<AutomationRevision>,
    started: bool,
    stop: Option<types::CancellationToken>,
    scheduler: Option<JoinHandle<()>>,
    active: HashMap<types::RunId, JoinHandle<()>>,
    retry_at: HashMap<String, i64>,
    backoff_until: i64,
    backoff_ms: u64,
    write_gate: Arc<tokio::sync::Mutex<()>>,
    wake: Arc<tokio::sync::Notify>,
}

fn manager(inner: &RuntimeInner) -> MutexGuard<'_, AutomationManager> {
    inner
        .automation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct ClaimedRun {
    task: Automation,
    run: AutomationRun,
    workspace: WorkspaceId,
}

enum ClaimOutcome {
    Started,
    Skipped,
    Busy(String),
    Storage(AgentError),
}

pub(crate) async fn start(inner: Arc<RuntimeInner>) -> Result<(), AgentError> {
    {
        let manager = manager(&inner);
        if manager.started {
            return Ok(());
        }
        if manager.scheduler.is_some() || manager.lease.is_some() {
            return Err(AgentError::AutomationUnavailable);
        }
    }
    let lease: Arc<dyn AutomationLease> =
        Arc::from(inner.dependencies.automations.claim_scheduler().await?);
    let snapshot = inner.dependencies.automations.load().await?;
    let mut document = match snapshot.bytes {
        Some(bytes) => AutomationDocument::parse(&bytes)?,
        None => AutomationDocument::default(),
    };
    let mut revision = snapshot.revision;
    let now = inner.dependencies.clock.wall_time_ms();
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
            run.finished_at = Some(now);
            changed = true;
            logging::warn!(
                task_id = %record.task.id,
                agent_run_id = %run.id,
                "agent.automation_run_recovered"
            );
        }
    }
    if changed {
        let bytes = document.encode()?;
        revision = lease.replace(&revision, &bytes).await?;
    }
    let wake = {
        let mut manager = manager(&inner);
        if manager.started {
            return Ok(());
        }
        manager.lease = Some(lease);
        manager.document = Some(document);
        manager.revision = Some(revision);
        manager.started = true;
        manager.stop = Some(types::CancellationToken::new());
        manager.backoff_ms = 0;
        manager.backoff_until = 0;
        manager.retry_at.clear();
        let wake = manager.wake.clone();
        let scheduler_inner = inner.clone();
        manager.scheduler = Some(tokio::spawn(async move {
            scheduler_loop(scheduler_inner).await;
        }));
        wake
    };
    wake.notify_one();
    logging::info!("agent.automation_scheduler_started");
    Ok(())
}

pub(crate) async fn stop(inner: Arc<RuntimeInner>, timeout: Duration) -> Result<(), AgentError> {
    let (stop, scheduler, active) = {
        let mut manager = manager(&inner);
        if !manager.started
            && manager.active.is_empty()
            && manager.scheduler.is_none()
            && manager.lease.is_none()
        {
            return Ok(());
        }
        manager.started = false;
        let stop = manager.stop.take();
        let scheduler = manager.scheduler.take();
        let active = manager.active.keys().cloned().collect::<Vec<_>>();
        (stop, scheduler, active)
    };
    if let Some(stop) = &stop {
        stop.cancel();
    }
    for run_id in &active {
        cancel_run(&inner, run_id);
    }
    let deadline = tokio::time::Instant::now() + timeout;
    let mut scheduler = scheduler;
    let mut scheduler_completed = false;
    let mut handles = Vec::new();
    let mut completed_handles = 0usize;
    let result = tokio::time::timeout_at(deadline, async {
        if let Some(handle) = scheduler.as_mut() {
            if handle.await.is_err() {
                logging::warn!("agent.automation_scheduler_task_ended_unexpectedly");
            }
            scheduler_completed = true;
        }
        handles = {
            let mut manager = manager(&inner);
            manager.active.drain().collect::<Vec<_>>()
        };
        for (run_id, _) in &handles {
            cancel_run(&inner, run_id);
        }
        for (run_id, handle) in handles.iter_mut() {
            if handle.await.is_err() {
                logging::warn!(
                    agent_run_id = %run_id,
                    "agent.automation_run_task_ended_unexpectedly"
                );
            }
            completed_handles += 1;
        }
        let gate = manager(&inner).write_gate.clone();
        let _guard = gate.lock().await;
        {
            let mut manager = manager(&inner);
            manager.lease = None;
            manager.document = None;
            manager.revision = None;
            manager.active.clear();
            manager.retry_at.clear();
            manager.backoff_until = 0;
            manager.backoff_ms = 0;
        }
    })
    .await;
    if result.is_err() {
        {
            let mut manager = manager(&inner);
            for (run_id, handle) in handles.into_iter().skip(completed_handles) {
                if !handle.is_finished() {
                    manager.active.insert(run_id, handle);
                }
            }
            if !scheduler_completed
                && manager.scheduler.is_none()
                && let Some(handle) = scheduler
                && !handle.is_finished()
            {
                manager.scheduler = Some(handle);
            }
        }
        let active = manager(&inner).active.keys().cloned().collect::<Vec<_>>();
        for run_id in &active {
            cancel_run(&inner, run_id);
        }
        logging::warn!("agent.automation_shutdown_timed_out");
        return Err(AgentError::ShutdownTimeout);
    }
    logging::info!("agent.automation_scheduler_stopped");
    Ok(())
}

pub(crate) async fn list(
    inner: Arc<RuntimeInner>,
    workspace: WorkspaceId,
) -> Result<Vec<Automation>, AgentError> {
    let document = current_document(&inner).await?;
    tasks_for_workspace(&inner, &document, &workspace).await
}

pub(crate) async fn update(
    inner: Arc<RuntimeInner>,
    workspace: WorkspaceId,
    command: AutomationCommand,
) -> Result<Vec<Automation>, AgentError> {
    let now = inner.dependencies.clock.wall_time_ms();
    for _ in 0..WRITE_ATTEMPTS {
        let (document, revision) = {
            let manager = manager(&inner);
            if !manager.started {
                return Err(AgentError::AutomationUnavailable);
            }
            let document = manager
                .document
                .clone()
                .ok_or(AgentError::AutomationUnavailable)?;
            let revision = manager
                .revision
                .clone()
                .ok_or(AgentError::AutomationUnavailable)?;
            (document, revision)
        };
        let mut next = document;
        apply_command(&inner, &mut next, &workspace, &command, now).await?;
        match write_document(&inner, &next, &revision).await {
            Ok(next_revision) => {
                {
                    let mut manager = manager(&inner);
                    if manager.revision.as_ref() == Some(&revision) {
                        manager.document = Some(next.clone());
                        manager.revision = Some(next_revision);
                    }
                }
                if let AutomationCommand::Cancel { id, .. } = &command
                    && let Some(run_id) = running_run(&next, id)
                {
                    cancel_run(&inner, &run_id);
                    logging::info!(
                        agent_run_id = %run_id,
                        task_id = %id,
                        "agent.automation_run_cancelled"
                    );
                }
                if let AutomationCommand::Delete { id, .. } = &command {
                    manager(&inner).retry_at.remove(id);
                }
                manager(&inner).wake.notify_one();
                return tasks_for_workspace(&inner, &next, &workspace).await;
            }
            Err(AgentError::AutomationConflict) => {
                refresh_document(&inner).await?;
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    Err(AgentError::AutomationConflict)
}

async fn refresh_document(inner: &Arc<RuntimeInner>) -> Result<(), AgentError> {
    let snapshot = inner.dependencies.automations.load().await?;
    let document = match snapshot.bytes {
        Some(bytes) => AutomationDocument::parse(&bytes)?,
        None => AutomationDocument::default(),
    };
    {
        let mut manager = manager(inner);
        manager.document = Some(document);
        manager.revision = Some(snapshot.revision);
    }
    Ok(())
}

async fn current_document(inner: &Arc<RuntimeInner>) -> Result<AutomationDocument, AgentError> {
    {
        let manager = manager(inner);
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

async fn tasks_for_workspace(
    inner: &Arc<RuntimeInner>,
    document: &AutomationDocument,
    workspace: &WorkspaceId,
) -> Result<Vec<Automation>, AgentError> {
    let mut result = Vec::new();
    for record in &document.records {
        let owner = inner
            .dependencies
            .automations
            .workspace_for_directory(&record.directory)
            .await?;
        if owner.as_ref() == Some(workspace) {
            let mut task = record.task.clone();
            task.queued = record.manual.unwrap_or(false);
            result.push(task);
        }
    }
    Ok(result)
}

async fn apply_command(
    inner: &Arc<RuntimeInner>,
    document: &mut AutomationDocument,
    workspace: &WorkspaceId,
    command: &AutomationCommand,
    now: i64,
) -> Result<(), AgentError> {
    let mut existing_index = None;
    if let Some(id) = command_id(command) {
        for (index, record) in document.records.iter().enumerate() {
            if record.task.id != *id {
                continue;
            }
            let owner = inner
                .dependencies
                .automations
                .workspace_for_directory(&record.directory)
                .await?;
            if owner.as_ref() == Some(workspace) {
                existing_index = Some(index);
            }
        }
        if existing_index.is_none() {
            return Err(AgentError::AutomationConflict);
        }
    }
    let existing = existing_index
        .and_then(|index| document.records.get(index))
        .cloned();
    if let Some(revision) = command_revision(command)
        && existing.as_ref().map(|record| record.task.revision) != Some(revision)
    {
        return Err(AgentError::AutomationConflict);
    }
    if existing
        .as_ref()
        .is_some_and(|record| record.task.cancelled_at.is_some())
        && !matches!(
            command,
            AutomationCommand::Cancel { .. } | AutomationCommand::Delete { .. }
        )
    {
        return Err(AgentError::AutomationConflict);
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
            validate_input(input)?;
            if let Some(file) = &input.session_file {
                validate_session_binding(inner, workspace, file).await?;
            }
            let anchor = existing
                .as_ref()
                .map(|record| record.task.created_at)
                .unwrap_or(now);
            let Some(next_run_at) = next_schedule_at(&input.schedule, now, anchor)? else {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            };
            if let Some(record) = existing {
                let created_at = record.task.created_at;
                let enabled = record.task.enabled || record.task.input.schedule.is_once_before(now);
                let target = &mut document
                    .records
                    .get_mut(existing_index.ok_or(AgentError::AutomationConflict)?)
                    .ok_or(AgentError::AutomationConflict)?
                    .task;
                *target = Automation {
                    id: record.task.id.clone(),
                    revision: record.task.revision + 1,
                    input: input.clone(),
                    enabled,
                    created_at,
                    next_run_at: if enabled { Some(next_run_at) } else { None },
                    cancelled_at: None,
                    runs: record.task.runs.clone(),
                    queued: record.manual.unwrap_or(false),
                    extra: record.task.extra.clone(),
                };
            } else {
                let task = Automation {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 1,
                    input: input.clone(),
                    enabled: true,
                    created_at: now,
                    next_run_at: Some(next_run_at),
                    cancelled_at: None,
                    runs: Vec::new(),
                    queued: false,
                    extra: Default::default(),
                };
                document.records.push(StoredAutomation {
                    directory: workspace.as_str().to_owned(),
                    task,
                    manual: None,
                    extra: Default::default(),
                });
            }
        }
        AutomationCommand::Run {
            revision,
            retry_run_id,
            ..
        } => {
            let index = existing_index.ok_or(AgentError::AutomationConflict)?;
            let record = document
                .records
                .get_mut(index)
                .ok_or(AgentError::AutomationConflict)?;
            if record.task.revision != *revision {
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
            let queued = record.manual == Some(true);
            record.manual = Some(true);
            if !queued {
                record.task.revision += 1;
            }
        }
        AutomationCommand::Pause { revision, .. } => {
            let index = existing_index.ok_or(AgentError::AutomationConflict)?;
            let record = document
                .records
                .get_mut(index)
                .ok_or(AgentError::AutomationConflict)?;
            if record.task.revision != *revision {
                return Err(AgentError::AutomationConflict);
            }
            record.task.enabled = false;
            record.task.next_run_at = None;
            record.task.revision += 1;
        }
        AutomationCommand::Resume { revision, .. } => {
            let index = existing_index.ok_or(AgentError::AutomationConflict)?;
            let record = document
                .records
                .get_mut(index)
                .ok_or(AgentError::AutomationConflict)?;
            if record.task.revision != *revision {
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
        AutomationCommand::Cancel { revision, .. } => {
            let index = existing_index.ok_or(AgentError::AutomationConflict)?;
            let record = document
                .records
                .get_mut(index)
                .ok_or(AgentError::AutomationConflict)?;
            if record.task.revision != *revision {
                return Err(AgentError::AutomationConflict);
            }
            if record.task.cancelled_at.is_none() {
                record.task.enabled = false;
                record.task.next_run_at = None;
                record.task.cancelled_at = Some(now);
                record.task.revision += 1;
            }
            record.manual = None;
        }
        AutomationCommand::Delete { revision, .. } => {
            let index = existing_index.ok_or(AgentError::AutomationConflict)?;
            let record = document
                .records
                .get(index)
                .ok_or(AgentError::AutomationConflict)?;
            if record.task.revision != *revision {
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
            document.records.remove(index);
        }
    }
    Ok(())
}

async fn validate_session_binding(
    inner: &Arc<RuntimeInner>,
    workspace: &WorkspaceId,
    file: &SessionFile,
) -> Result<(), AgentError> {
    let stored = inner
        .dependencies
        .sessions
        .load(workspace.clone(), file.clone())
        .await?;
    let document = SessionDocument::parse(&stored.bytes)?;
    if document.parent_session().is_some() {
        return Err(AgentError::InvalidCommand("session_file".to_owned()));
    }
    Ok(())
}

fn command_id(command: &AutomationCommand) -> Option<&String> {
    match command {
        AutomationCommand::Save { id, .. } => id.as_ref(),
        AutomationCommand::Run { id, .. }
        | AutomationCommand::Pause { id, .. }
        | AutomationCommand::Resume { id, .. }
        | AutomationCommand::Cancel { id, .. }
        | AutomationCommand::Delete { id, .. } => Some(id),
    }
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

async fn scheduler_loop(inner: Arc<RuntimeInner>) {
    loop {
        let (stop, wake, next) = {
            let manager = manager(&inner);
            if !manager.started {
                return;
            }
            let Some(stop) = manager.stop.clone() else {
                return;
            };
            let now = inner.dependencies.clock.wall_time_ms();
            (stop, manager.wake.clone(), next_wake(&manager, now))
        };
        let now = inner.dependencies.clock.wall_time_ms();
        match next {
            Some(at) if at > now => {
                let wait = Duration::from_millis((at - now).clamp(1, 60_000) as u64);
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => {}
                    _ = inner.dependencies.clock.sleep(wait, stop.clone()) => {}
                }
            }
            Some(_) => {}
            None => {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => {}
                }
            }
        }
        dispatch_due(inner.clone()).await;
    }
}

fn next_wake(manager: &AutomationManager, now: i64) -> Option<i64> {
    let document = manager.document.as_ref()?;
    let mut earliest = None;
    for record in &document.records {
        if record.task.cancelled_at.is_some() {
            continue;
        }
        if record
            .task
            .runs
            .first()
            .is_some_and(|run| run.status == AutomationRunStatus::Running)
        {
            continue;
        }
        let base = if record.manual == Some(true) {
            Some(now)
        } else if record.task.enabled {
            record.task.next_run_at
        } else {
            None
        };
        let Some(base) = base else {
            continue;
        };
        let retry = manager.retry_at.get(&record.task.id).copied().unwrap_or(0);
        let due = base.max(retry).max(manager.backoff_until);
        earliest = Some(earliest.map_or(due, |current: i64| current.min(due)));
    }
    earliest
}

fn next_due(inner: &Arc<RuntimeInner>, now: i64) -> Option<StoredAutomation> {
    let manager = manager(inner);
    let document = manager.document.as_ref()?;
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
            let base = if record.manual == Some(true) {
                now
            } else if record.task.enabled {
                match record.task.next_run_at {
                    Some(at) => at,
                    None => return false,
                }
            } else {
                return false;
            };
            let retry = manager.retry_at.get(&record.task.id).copied().unwrap_or(0);
            base.max(retry).max(manager.backoff_until) <= now
        })
        .cloned()
}

async fn dispatch_due(inner: Arc<RuntimeInner>) {
    loop {
        {
            let manager = manager(&inner);
            if !manager.started
                || manager
                    .stop
                    .as_ref()
                    .is_some_and(types::CancellationToken::is_cancelled)
            {
                return;
            }
        }
        let now = inner.dependencies.clock.wall_time_ms();
        let Some(record) = next_due(&inner, now) else {
            return;
        };
        match claim_and_start(inner.clone(), record, now).await {
            ClaimOutcome::Started | ClaimOutcome::Skipped => continue,
            ClaimOutcome::Busy(task_id) => {
                retry_task(&inner, &task_id, now + RETRY_BUSY_MS);
                continue;
            }
            ClaimOutcome::Storage(error) => {
                storage_backoff(&inner, &error, now);
                return;
            }
        }
    }
}

async fn claim_and_start(
    inner: Arc<RuntimeInner>,
    record: StoredAutomation,
    now: i64,
) -> ClaimOutcome {
    let workspace = match inner
        .dependencies
        .automations
        .workspace_for_directory(&record.directory)
        .await
    {
        Ok(Some(workspace)) => workspace,
        Ok(None) => {
            retry_task(&inner, &record.task.id, now + BACKOFF_MAX_MS as i64);
            logging::warn!(
                task_id = %record.task.id,
                "agent.automation_workspace_is_unavailable"
            );
            return ClaimOutcome::Skipped;
        }
        Err(error) => return ClaimOutcome::Storage(error),
    };
    if let Some(file) = &record.task.input.session_file
        && session_busy(&inner, &workspace, file)
    {
        return ClaimOutcome::Busy(record.task.id.clone());
    }
    let original = record.clone();
    let claimed = match claim_record(&inner, &record, &workspace, now).await {
        Ok(Some(claimed)) => claimed,
        Ok(None) => return ClaimOutcome::Skipped,
        Err(error) => return ClaimOutcome::Storage(error),
    };
    start_claimed(inner, claimed, original).await
}

async fn claim_record(
    inner: &Arc<RuntimeInner>,
    record: &StoredAutomation,
    workspace: &WorkspaceId,
    now: i64,
) -> Result<Option<ClaimedRun>, AgentError> {
    for _ in 0..WRITE_ATTEMPTS {
        let (document, revision, task) = {
            let manager = manager(inner);
            if !manager.started
                || manager
                    .stop
                    .as_ref()
                    .is_some_and(types::CancellationToken::is_cancelled)
            {
                return Ok(None);
            }
            let Some(document) = manager.document.clone() else {
                return Ok(None);
            };
            let Some(revision) = manager.revision.clone() else {
                return Ok(None);
            };
            let Some(current) = document.find(&record.task.id) else {
                return Ok(None);
            };
            if current.task.revision != record.task.revision
                || current.task.cancelled_at.is_some()
                || current
                    .task
                    .runs
                    .first()
                    .is_some_and(|run| run.status == AutomationRunStatus::Running)
            {
                return Ok(None);
            }
            let manual = current.manual == Some(true);
            let due = manual || current.task.next_run_at.is_some_and(|at| at <= now);
            if !due {
                return Ok(None);
            }
            let task = current.task.clone();
            (document, revision, task)
        };
        let mut next = document;
        let run = run_started(now, task.input.session_file.clone());
        let scheduled = task.enabled && task.next_run_at.is_some_and(|at| at <= now);
        let next_run_at = if scheduled {
            next_schedule_at(&task.input.schedule, now, task.created_at)?
        } else {
            task.next_run_at
        };
        {
            let Some(current) = next.find_mut(&task.id) else {
                return Ok(None);
            };
            current.manual = None;
            current.task.enabled = current.task.enabled && next_run_at.is_some();
            current.task.next_run_at = if current.task.enabled {
                next_run_at
            } else {
                None
            };
            current.task.runs.insert(0, run.clone());
            current.task.runs.truncate(RUNS_KEPT);
        }
        match write_document(inner, &next, &revision).await {
            Ok(next_revision) => {
                {
                    let mut manager = manager(inner);
                    if manager.revision.as_ref() == Some(&revision) {
                        manager.document = Some(next);
                        manager.revision = Some(next_revision);
                    }
                    manager.retry_at.remove(&task.id);
                }
                logging::info!(
                    agent_run_id = %run.id,
                    task_id = %task.id,
                    "agent.automation_run_claimed"
                );
                return Ok(Some(ClaimedRun {
                    task,
                    run,
                    workspace: workspace.clone(),
                }));
            }
            Err(AgentError::AutomationConflict) => {
                refresh_document(inner).await?;
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

async fn start_claimed(
    inner: Arc<RuntimeInner>,
    claimed: ClaimedRun,
    original: StoredAutomation,
) -> ClaimOutcome {
    let ClaimedRun {
        task,
        run,
        workspace,
    } = claimed;
    let handle = match inner
        .clone()
        .open_session(
            workspace.clone(),
            match task.input.session_file.clone() {
                Some(file) => SessionOpenRequest::Existing(file),
                None => SessionOpenRequest::NewDraft,
            },
        )
        .await
    {
        Ok(handle) => handle,
        Err(error) => {
            finish_outcome(
                inner,
                &task.id,
                &run.id,
                task.revision,
                run.started_at,
                RunOutcome::Failed(error),
            )
            .await;
            return ClaimOutcome::Skipped;
        }
    };
    if task.input.session_file.is_none()
        && let Err(error) = update_run_session(&inner, &task.id, &run.id, handle.file()).await
    {
        finish_outcome(
            inner,
            &task.id,
            &run.id,
            task.revision,
            run.started_at,
            RunOutcome::Failed(error),
        )
        .await;
        return ClaimOutcome::Skipped;
    }
    let Some(stop) = manager(&inner).stop.clone() else {
        revert_claim(&inner, &original, &run.id).await;
        return ClaimOutcome::Skipped;
    };
    if stop.is_cancelled() {
        revert_claim(&inner, &original, &run.id).await;
        return ClaimOutcome::Skipped;
    }
    let selection = match resolve_selection(&inner, &task, stop.clone()).await {
        Ok(selection) => selection,
        Err(error) => {
            let outcome = if stop.is_cancelled() {
                RunOutcome::Cancelled
            } else {
                RunOutcome::Failed(error)
            };
            finish_outcome(
                inner,
                &task.id,
                &run.id,
                task.revision,
                run.started_at,
                outcome,
            )
            .await;
            return ClaimOutcome::Skipped;
        }
    };
    if stop.is_cancelled() || task_cancelled(&inner, &task.id) {
        finish_outcome(
            inner,
            &task.id,
            &run.id,
            task.revision,
            run.started_at,
            RunOutcome::Cancelled,
        )
        .await;
        return ClaimOutcome::Skipped;
    }
    let Some(state) = inner.session_state(&handle) else {
        finish_outcome(
            inner,
            &task.id,
            &run.id,
            task.revision,
            run.started_at,
            RunOutcome::Failed(AgentError::RunFailed),
        )
        .await;
        return ClaimOutcome::Skipped;
    };
    let Ok(run_id) = types::RunId::parse(&run.id) else {
        finish_outcome(
            inner,
            &task.id,
            &run.id,
            task.revision,
            run.started_at,
            RunOutcome::Failed(AgentError::RunFailed),
        )
        .await;
        return ClaimOutcome::Skipped;
    };
    let internal = InternalRun {
        run_id: run_id.clone(),
        workspace: workspace.clone(),
        session: handle.clone(),
        source: RunSource::Automation {
            task_id: task.id.clone(),
            run_id: run.id.clone(),
        },
    };
    let message = automation_message(&task).with_automation(automation_source(&task, &run.id));
    let run_handle = match inner.clone().prepare(
        state,
        internal,
        message,
        RunOptions::new(selection),
        RunKind::Chat,
        None,
        RunAdmissionMode::Internal,
    ) {
        Ok(handle) => handle,
        Err(error) => {
            if matches!(error, AgentError::RunActive) {
                revert_claim(&inner, &original, &run.id).await;
                return ClaimOutcome::Busy(task.id);
            }
            finish_outcome(
                inner,
                &task.id,
                &run.id,
                task.revision,
                run.started_at,
                RunOutcome::Failed(error),
            )
            .await;
            return ClaimOutcome::Skipped;
        }
    };
    let finish_inner = inner.clone();
    let task_id = task.id.clone();
    let record_run_id = run.id.clone();
    let finish_run_id = run_id.clone();
    let control_run_id = run_id.clone();
    let claimed_revision = task.revision;
    let started_at = run.started_at;
    let span = logging::info_span!(
        "agent_automation_run",
        run_id = %run_handle.id(),
        task_id = %task_id
    );
    let join = tokio::spawn(
        async move {
            if task_cancelled(&finish_inner, &task_id) {
                cancel_run(&finish_inner, &control_run_id);
            }
            if let Err(error) = run_handle.start() {
                logging::warn!(
                    agent_run_id = %run_handle.id(),
                    error.code = error.code(),
                    "agent.automation_run_did_not_start"
                );
            }
            let outcome = run_handle.completion().await;
            finish_run(
                finish_inner,
                task_id,
                record_run_id,
                finish_run_id,
                claimed_revision,
                started_at,
                outcome,
            )
            .await;
        }
        .instrument(span),
    );
    {
        let mut manager = manager(&inner);
        manager.active.insert(run_id, join);
    }
    manager(&inner).wake.notify_one();
    ClaimOutcome::Started
}

fn session_busy(inner: &RuntimeInner, workspace: &WorkspaceId, file: &SessionFile) -> bool {
    let key = SessionKey::from_parts(workspace, file);
    inner
        .sessions
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
        .is_some_and(|state| state.is_running())
}

fn task_cancelled(inner: &RuntimeInner, task_id: &str) -> bool {
    manager(inner)
        .document
        .as_ref()
        .and_then(|document| document.find(task_id))
        .is_some_and(|record| record.task.cancelled_at.is_some())
}

fn retry_task(inner: &RuntimeInner, task_id: &str, at: i64) {
    manager(inner).retry_at.insert(task_id.to_owned(), at);
}

fn storage_backoff(inner: &RuntimeInner, error: &AgentError, now: i64) {
    {
        let mut manager = manager(inner);
        manager.backoff_ms = if manager.backoff_ms == 0 {
            BACKOFF_START_MS
        } else {
            manager.backoff_ms.saturating_mul(2).min(BACKOFF_MAX_MS)
        };
        manager.backoff_until = now.saturating_add(manager.backoff_ms as i64);
    }
    logging::warn!(error.code = error.code(), "agent.automation_storage_failed");
}

fn storage_ok(inner: &RuntimeInner) {
    let mut manager = manager(inner);
    manager.backoff_ms = 0;
    manager.backoff_until = 0;
}

async fn write_document(
    inner: &Arc<RuntimeInner>,
    document: &AutomationDocument,
    expected: &AutomationRevision,
) -> Result<AutomationRevision, AgentError> {
    let bytes = document.encode()?;
    let gate = manager(inner).write_gate.clone();
    let _guard = gate.lock().await;
    let lease = {
        let manager = manager(inner);
        manager
            .lease
            .clone()
            .ok_or(AgentError::AutomationUnavailable)?
    };
    let result = lease.replace(expected, &bytes).await;
    if result.is_ok() {
        storage_ok(inner);
    }
    result
}

async fn update_run_session(
    inner: &Arc<RuntimeInner>,
    task_id: &str,
    run_id: &str,
    file: &SessionFile,
) -> Result<(), AgentError> {
    for _ in 0..WRITE_ATTEMPTS {
        let (document, revision) = {
            let manager = manager(inner);
            let document = manager
                .document
                .clone()
                .ok_or(AgentError::AutomationUnavailable)?;
            let revision = manager
                .revision
                .clone()
                .ok_or(AgentError::AutomationUnavailable)?;
            (document, revision)
        };
        let mut next = document;
        let Some(record) = next.find_mut(task_id) else {
            refresh_document(inner).await?;
            continue;
        };
        let Some(run) = record.task.runs.iter_mut().find(|run| run.id == run_id) else {
            refresh_document(inner).await?;
            continue;
        };
        run.session_file = Some(file.clone());
        match write_document(inner, &next, &revision).await {
            Ok(next_revision) => {
                let mut manager = manager(inner);
                if manager.revision.as_ref() == Some(&revision) {
                    manager.document = Some(next);
                    manager.revision = Some(next_revision);
                }
                return Ok(());
            }
            Err(AgentError::AutomationConflict) => {
                refresh_document(inner).await?;
            }
            Err(error) => return Err(error),
        }
    }
    Err(AgentError::AutomationConflict)
}

async fn revert_claim(inner: &Arc<RuntimeInner>, original: &StoredAutomation, run_id: &str) {
    for _ in 0..WRITE_ATTEMPTS {
        let (document, revision) = {
            let manager = manager(inner);
            let Some(document) = manager.document.clone() else {
                return;
            };
            let Some(revision) = manager.revision.clone() else {
                return;
            };
            (document, revision)
        };
        let mut next = document;
        let Some(record) = next.find_mut(&original.task.id) else {
            return;
        };
        if record.task.revision == original.task.revision {
            if record.task.runs.first().is_some_and(|run| run.id == run_id) {
                *record = original.clone();
            } else {
                return;
            }
        } else {
            let Some(position) = record.task.runs.iter().position(|run| run.id == run_id) else {
                return;
            };
            record.task.runs.remove(position);
        }
        match write_document(inner, &next, &revision).await {
            Ok(next_revision) => {
                let mut manager = manager(inner);
                if manager.revision.as_ref() == Some(&revision) {
                    manager.document = Some(next);
                    manager.revision = Some(next_revision);
                }
                return;
            }
            Err(AgentError::AutomationConflict) => {
                if refresh_document(inner).await.is_err() {
                    return;
                }
                continue;
            }
            Err(_) => return,
        }
    }
}

async fn finish_outcome(
    inner: Arc<RuntimeInner>,
    task_id: &str,
    run_id: &str,
    claimed_revision: u64,
    started_at: i64,
    outcome: RunOutcome,
) {
    let Ok(parsed) = types::RunId::parse(run_id) else {
        return;
    };
    finish_run(
        inner,
        task_id.to_owned(),
        run_id.to_owned(),
        parsed,
        claimed_revision,
        started_at,
        outcome,
    )
    .await;
}

async fn finish_run(
    inner: Arc<RuntimeInner>,
    task_id: String,
    record_run_id: String,
    run_id: types::RunId,
    claimed_revision: u64,
    started_at: i64,
    outcome: RunOutcome,
) {
    let result =
        finish_run_once(&inner, &task_id, &record_run_id, claimed_revision, &outcome).await;
    {
        let mut manager = manager(&inner);
        manager.active.remove(&run_id);
    }
    manager(&inner).wake.notify_one();
    match result {
        Ok(()) => match &outcome {
            RunOutcome::Failed(error)
            | RunOutcome::Limited(error)
            | RunOutcome::ResultUnknown(error) => logging::info!(
                agent_run_id = %run_id,
                task_id = %task_id,
                duration_ms = inner
                    .dependencies
                    .clock
                    .wall_time_ms()
                    .saturating_sub(started_at),
                status = outcome_status(&outcome),
                error.code = error.code(),
                "agent.automation_run_finished"
            ),
            _ => logging::info!(
                agent_run_id = %run_id,
                task_id = %task_id,
                duration_ms = inner
                    .dependencies
                    .clock
                    .wall_time_ms()
                    .saturating_sub(started_at),
                status = outcome_status(&outcome),
                "agent.automation_run_finished"
            ),
        },
        Err(error) => logging::warn!(
            agent_run_id = %run_id,
            task_id = %task_id,
            error.code = error.code(),
            "agent.automation_result_was_not_saved"
        ),
    }
}

async fn finish_run_once(
    inner: &Arc<RuntimeInner>,
    task_id: &str,
    run_id: &str,
    claimed_revision: u64,
    outcome: &RunOutcome,
) -> Result<(), AgentError> {
    for _ in 0..WRITE_ATTEMPTS {
        let snapshot = inner.dependencies.automations.load().await?;
        let Some(bytes) = snapshot.bytes else {
            return Ok(());
        };
        let mut document = AutomationDocument::parse(&bytes)?;
        let finished_at = inner.dependencies.clock.wall_time_ms();
        let Some(record) = document.find_mut(task_id) else {
            return Ok(());
        };
        let Some(run) = record.task.runs.iter_mut().find(|run| run.id == run_id) else {
            return Ok(());
        };
        run.status = automation_record_status(outcome);
        run.finished_at = Some(finished_at);
        run.error = run_error(outcome);
        if record.task.revision == claimed_revision {
            let next = if record.task.enabled
                && record.task.input.schedule.supports_next()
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
        match write_document(inner, &document, &snapshot.revision).await {
            Ok(revision) => {
                let mut manager = manager(inner);
                if manager.revision.as_ref() == Some(&snapshot.revision) {
                    manager.document = Some(document);
                    manager.revision = Some(revision);
                }
                return Ok(());
            }
            Err(AgentError::AutomationConflict) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(AgentError::AutomationConflict)
}

fn running_run(document: &AutomationDocument, task_id: &str) -> Option<types::RunId> {
    let record = document.find(task_id)?;
    let run = record
        .task
        .runs
        .first()
        .filter(|run| run.status == AutomationRunStatus::Running)?;
    types::RunId::parse(&run.id).ok()
}

fn cancel_run(inner: &Arc<RuntimeInner>, run_id: &types::RunId) {
    let control = inner
        .runs
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(run_id)
        .cloned();
    if let Some(control) = control {
        control.cancel();
    }
}

async fn resolve_selection(
    inner: &Arc<RuntimeInner>,
    task: &Automation,
    cancel: types::CancellationToken,
) -> Result<ModelSelection, AgentError> {
    let mut request =
        ModelResolveRequest::new(task.input.provider_id.clone(), task.input.model_id.clone());
    if let Some(level) = task.input.thinking_level {
        request = request.with_thinking_level(level);
    }
    if let Some(protocol) = task.input.protocol {
        request = request.with_protocol(protocol);
    }
    let selection = inner
        .dependencies
        .model_resolver
        .resolve(request, cancel)
        .await?;
    selection.validate()?;
    Ok(selection)
}

pub(crate) fn automation_source(task: &Automation, run_id: &str) -> AutomationSource {
    AutomationSource {
        task_id: task.id.clone(),
        run_id: run_id.to_owned(),
        name: task.input.name.clone(),
    }
}

pub(crate) fn automation_message(task: &Automation) -> UserMessage {
    UserMessage::new(task.input.prompt.clone())
}

pub(crate) fn automation_record_status(outcome: &RunOutcome) -> AutomationRunStatus {
    match outcome {
        RunOutcome::Completed => AutomationRunStatus::Completed,
        RunOutcome::Cancelled => AutomationRunStatus::Cancelled,
        RunOutcome::Failed(_) | RunOutcome::Limited(_) => AutomationRunStatus::Failed,
        RunOutcome::ResultUnknown(_) | RunOutcome::Interrupted => AutomationRunStatus::Interrupted,
    }
}

fn outcome_status(outcome: &RunOutcome) -> &'static str {
    match outcome {
        RunOutcome::Completed => "completed",
        RunOutcome::Failed(_) => "failed",
        RunOutcome::Cancelled => "cancelled",
        RunOutcome::Interrupted => "interrupted",
        RunOutcome::Limited(_) => "limited",
        RunOutcome::ResultUnknown(_) => "result_unknown",
    }
}

pub(crate) fn run_error(outcome: &RunOutcome) -> Option<String> {
    match outcome {
        RunOutcome::Failed(error)
        | RunOutcome::Limited(error)
        | RunOutcome::ResultUnknown(error) => Some(error.code().to_owned()),
        _ => None,
    }
}

pub(crate) fn run_started(now: i64, session_file: Option<SessionFile>) -> AutomationRun {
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
