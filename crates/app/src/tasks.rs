use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use agent::AgentError;
use tokio::sync::oneshot;
use types::CancellationToken;
use uuid::Uuid;

use crate::adapters::run_admission::AgentManager;
use crate::contracts::TaskDisplay;
use crate::*;

const MAX_EXPIRED_AGENT_APPROVALS: usize = 256;
const PROGRESS_WINDOW: Duration = Duration::from_millis(50);

pub(crate) type QuestionValidator =
    Arc<dyn Fn(&QuestionAnswer) -> Result<(), AppError> + Send + Sync>;
type QuestionResponder = oneshot::Sender<Result<QuestionAnswer, AppError>>;
type ApprovalResponder = oneshot::Sender<Result<ApprovalDecision, AppError>>;

struct TaskRecord {
    execution_id: u64,
    snapshot: TaskSnapshot,
    cancel_token: CancellationToken,
    on_cancel: Option<Arc<dyn Fn() + Send + Sync>>,
    project_id: Option<u64>,
    retry: Option<TaskRetryInput>,
    last_published: Instant,
    flush: Option<tokio::task::AbortHandle>,
}

#[derive(Clone, Debug)]
pub(crate) enum TaskRetryInput {
    AssetImport {
        sources: Vec<std::path::PathBuf>,
        directory: AssetPath,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TaskDescriptor {
    name: String,
    task_type: TaskType,
    source: TaskSource,
    retry: Option<TaskRetryInput>,
}

impl TaskDescriptor {
    pub(crate) fn new(task_type: TaskType) -> Self {
        Self {
            task_type,
            ..Self::default()
        }
    }

    pub(crate) fn named(mut self, name: impl Into<String>) -> Self {
        self.name = display_task_name(name.into());
        self
    }

    pub(crate) fn with_source(mut self, source: TaskSource) -> Self {
        self.source = source;
        self
    }

    pub(crate) fn with_retry(mut self, retry: TaskRetryInput) -> Self {
        self.retry = Some(retry);
        self
    }

    fn is_unspecified(&self) -> bool {
        self.name.is_empty()
            && self.task_type == TaskType::Other
            && self.source.is_empty()
            && self.retry.is_none()
    }
}

fn display_task_name(name: String) -> String {
    name.trim().chars().take(120).collect()
}

fn retry_available(state: &TaskState, retry: &Option<TaskRetryInput>) -> bool {
    if retry.is_none() {
        return false;
    }
    match state {
        TaskState::Failed(_) | TaskState::Interrupted => true,
        TaskState::Queued
        | TaskState::Running
        | TaskState::Succeeded
        | TaskState::Cancelled
        | TaskState::ResultUnknown(_) => false,
    }
}

fn retry_inputs_available(retry: &TaskRetryInput) -> bool {
    match retry {
        TaskRetryInput::AssetImport { sources, .. } => sources
            .iter()
            .all(|source| std::fs::metadata(source).is_ok()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApprovalKind {
    Agent,
    GenerationCost,
}

fn approval_kind(request: &ApprovalRequest) -> ApprovalKind {
    match request {
        ApprovalRequest::SemanticGenerationGate { .. } => ApprovalKind::GenerationCost,
        ApprovalRequest::ProcessLaunch { .. }
        | ApprovalRequest::NonLoopbackHttp { .. }
        | ApprovalRequest::BundleInstall { .. }
        | ApprovalRequest::BundleRemoval { .. }
        | ApprovalRequest::RuntimeProbe { .. }
        | ApprovalRequest::AgentCommand { .. }
        | ApprovalRequest::AgentPatch { .. }
        | ApprovalRequest::AgentPluginTool { .. } => ApprovalKind::Agent,
    }
}

fn approval_expired_error(kind: ApprovalKind) -> AppError {
    match kind {
        ApprovalKind::Agent => AgentError::ApprovalInvalid.into(),
        ApprovalKind::GenerationCost => app_error("app.request_expired"),
    }
}

struct PendingQuestionRecord {
    project_id: Option<u64>,
    execution_id: Option<u64>,
    question: PendingQuestion,
    validator: Option<QuestionValidator>,
    responder: oneshot::Sender<Result<QuestionAnswer, AppError>>,
}

struct PendingApprovalRecord {
    project_id: Option<u64>,
    execution_id: Option<u64>,
    approval: PendingApproval,
    kind: ApprovalKind,
    responder: oneshot::Sender<Result<ApprovalDecision, AppError>>,
}

#[derive(Default)]
pub(crate) struct TaskRegistry {
    tasks: HashMap<TaskId, TaskRecord>,
    order: Vec<TaskId>,
    pending_questions: HashMap<QuestionId, PendingQuestionRecord>,
    pending_approvals: HashMap<ApprovalId, PendingApprovalRecord>,
    expired_agent_approvals: HashSet<ApprovalId>,
    expired_agent_approval_order: VecDeque<ApprovalId>,
    expired_generation_approvals: HashSet<ApprovalId>,
    expired_generation_approval_order: VecDeque<ApprovalId>,
}

impl TaskRegistry {
    fn record_expired_agent_approval(&mut self, id: ApprovalId) {
        if self.expired_agent_approvals.insert(id.clone()) {
            self.expired_agent_approval_order.push_back(id);
            while self.expired_agent_approval_order.len() > MAX_EXPIRED_AGENT_APPROVALS {
                if let Some(oldest) = self.expired_agent_approval_order.pop_front() {
                    self.expired_agent_approvals.remove(&oldest);
                }
            }
        }
    }

    fn record_expired_generation_approval(&mut self, id: ApprovalId) {
        if self.expired_generation_approvals.insert(id.clone()) {
            self.expired_generation_approval_order.push_back(id);
            while self.expired_generation_approval_order.len() > MAX_EXPIRED_AGENT_APPROVALS {
                if let Some(oldest) = self.expired_generation_approval_order.pop_front() {
                    self.expired_generation_approvals.remove(&oldest);
                }
            }
        }
    }

    fn record_expired_approval(&mut self, id: ApprovalId, kind: ApprovalKind) {
        match kind {
            ApprovalKind::Agent => self.record_expired_agent_approval(id),
            ApprovalKind::GenerationCost => self.record_expired_generation_approval(id),
        }
    }
}

pub(crate) struct RegisteredTask {
    pub(crate) task_id: TaskId,
    pub(crate) execution_id: u64,
    pub(crate) cancel: CancellationToken,
}

impl TaskRegistry {
    pub(crate) fn snapshots(&self) -> Vec<TaskSnapshot> {
        self.order
            .iter()
            .filter_map(|id| self.tasks.get(id).map(|record| record.snapshot.clone()))
            .collect()
    }

    pub(crate) fn seed_recovered_tasks(
        &mut self,
        project_id: u64,
        snapshots: Vec<TaskSnapshot>,
    ) -> Vec<TaskSnapshot> {
        let mut inserted = Vec::new();
        for snapshot in snapshots {
            let id = snapshot.id.clone();
            if self.tasks.contains_key(&id) {
                continue;
            }
            self.order.push(id.clone());
            self.tasks.insert(
                id,
                TaskRecord {
                    execution_id: 0,
                    snapshot: snapshot.clone(),
                    cancel_token: CancellationToken::new(),
                    on_cancel: None,
                    project_id: Some(project_id),
                    retry: None,
                    last_published: Instant::now(),
                    flush: None,
                },
            );
            inserted.push(snapshot);
        }
        inserted
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn seed_snapshot_tasks(&mut self, snapshots: Vec<TaskSnapshot>) {
        for snapshot in snapshots {
            let id = snapshot.id.clone();
            if !self.tasks.contains_key(&id) {
                self.order.push(id.clone());
            }
            self.tasks.insert(
                id,
                TaskRecord {
                    execution_id: 0,
                    snapshot,
                    cancel_token: CancellationToken::new(),
                    on_cancel: None,
                    project_id: None,
                    retry: None,
                    last_published: Instant::now(),
                    flush: None,
                },
            );
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn clear_snapshot_tasks(&mut self) {
        self.tasks.clear();
        self.order.clear();
    }

    pub(crate) fn task(&self, id: &TaskId) -> Option<TaskSnapshot> {
        self.tasks.get(id).map(|record| record.snapshot.clone())
    }

    pub(crate) fn pending_questions(&self) -> Vec<PendingQuestion> {
        let mut items: Vec<PendingQuestion> = self
            .pending_questions
            .values()
            .map(|record| record.question.clone())
            .collect();
        items.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
        items
    }

    pub(crate) fn pending_approvals(&self) -> Vec<PendingApproval> {
        let mut items: Vec<PendingApproval> = self
            .pending_approvals
            .values()
            .map(|record| record.approval.clone())
            .collect();
        items.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
        items
    }
}

pub(crate) fn is_terminal_state(state: &TaskState) -> bool {
    match state {
        TaskState::Queued | TaskState::Running => false,
        TaskState::Succeeded
        | TaskState::Failed(_)
        | TaskState::Cancelled
        | TaskState::Interrupted
        | TaskState::ResultUnknown(_) => true,
    }
}

fn is_clearable_state(state: &TaskState) -> bool {
    match state {
        TaskState::Succeeded
        | TaskState::Failed(_)
        | TaskState::Cancelled
        | TaskState::Interrupted => true,
        TaskState::Queued | TaskState::Running | TaskState::ResultUnknown(_) => false,
    }
}

fn task_state_label(state: &TaskState) -> &'static str {
    match state {
        TaskState::Queued => "queued",
        TaskState::Running => "running",
        TaskState::Succeeded => "succeeded",
        TaskState::Failed(_) => "failed",
        TaskState::Cancelled => "cancelled",
        TaskState::Interrupted => "interrupted",
        TaskState::ResultUnknown(_) => "result_unknown",
    }
}

impl AppHandle {
    #[cfg(test)]
    pub(crate) fn register_task(
        &self,
        task_id: TaskId,
        project_id: Option<u64>,
        initial_state: TaskState,
        on_cancel: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> RegisteredTask {
        self.register_task_with(
            task_id,
            project_id,
            initial_state,
            TaskDescriptor::default(),
            on_cancel,
        )
    }

    pub(crate) fn register_task_with(
        &self,
        task_id: TaskId,
        project_id: Option<u64>,
        initial_state: TaskState,
        mut descriptor: TaskDescriptor,
        on_cancel: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> RegisteredTask {
        let cancel = CancellationToken::new();
        let mut state = self.state();
        let execution_id = state.id();
        if descriptor.is_unspecified()
            && let Some(existing) = state.tasks.tasks.get(&task_id)
        {
            descriptor.name = existing.snapshot.display.name.clone();
            descriptor.task_type = existing.snapshot.display.task_type;
            descriptor.source = existing.snapshot.display.source.clone();
            descriptor.retry = existing.retry.clone();
        }
        if descriptor.source.project_id.is_none() {
            descriptor.source.project_id = project_id;
        }
        if descriptor.source.project_name.is_none()
            && project_id.is_some()
            && state.project.as_ref().map(|project| project.id) == project_id
            && let Some(project) = state.project.as_ref()
        {
            descriptor
                .source
                .set_project_name(project.summary.name().to_owned());
        }
        let retryable = retry_available(&initial_state, &descriptor.retry);
        let mut display = Box::new(TaskDisplay::new(
            descriptor.name,
            descriptor.task_type,
            descriptor.source,
        ));
        display.retryable = retryable;
        if is_terminal_state(&initial_state) {
            display.finished_at = Some(display.started_at);
        }
        let snapshot = TaskSnapshot {
            id: task_id.clone(),
            display,
            progress: None,
            cancellation_requested: false,
            state: initial_state,
        };
        if !state.tasks.tasks.contains_key(&task_id) {
            state.tasks.order.push(task_id.clone());
        }
        state.tasks.tasks.insert(
            task_id.clone(),
            TaskRecord {
                execution_id,
                snapshot: snapshot.clone(),
                cancel_token: cancel.clone(),
                on_cancel,
                project_id,
                retry: descriptor.retry,
                last_published: Instant::now(),
                flush: None,
            },
        );
        state.emit(AppEvent::TaskChanged { task: snapshot });
        logging::info!(task_id = %task_id, "app.task_registered");
        RegisteredTask {
            task_id,
            execution_id,
            cancel,
        }
    }

    pub(crate) fn update_task_state(
        &self,
        task_id: &TaskId,
        execution_id: u64,
        new_state: TaskState,
        progress: Option<TaskProgress>,
    ) -> bool {
        if is_terminal_state(&new_state) {
            return false;
        }
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task_id) else {
            return false;
        };
        if record.execution_id != execution_id || is_terminal_state(&record.snapshot.state) {
            return false;
        }
        record.snapshot.state = new_state;
        if let Some(progress) = progress {
            record.snapshot.progress = Some(progress);
        }
        record.last_published = Instant::now();
        if let Some(flush) = record.flush.take() {
            flush.abort();
        }
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
        true
    }

    pub(crate) fn update_task_progress(
        &self,
        task_id: &TaskId,
        execution_id: u64,
        progress: TaskProgress,
    ) -> bool {
        let now = Instant::now();
        let weak = Arc::downgrade(&self.0);
        let runtime = self.0.runtime.clone();
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task_id) else {
            return false;
        };
        if record.execution_id != execution_id || is_terminal_state(&record.snapshot.state) {
            return false;
        }
        let was_queued = matches!(record.snapshot.state, TaskState::Queued);
        if was_queued {
            record.snapshot.state = TaskState::Running;
        }
        if !was_queued
            && matches!(record.snapshot.state, TaskState::Running)
            && now.duration_since(record.last_published) < PROGRESS_WINDOW
        {
            record.snapshot.progress = Some(progress);
            if record.flush.is_none() {
                let deadline = record.last_published + PROGRESS_WINDOW;
                let task_id = task_id.clone();
                let flush = runtime.spawn(async move {
                    if let Some(delay) = deadline.checked_duration_since(Instant::now()) {
                        tokio::time::sleep(delay).await;
                    }
                    let Some(shared) = weak.upgrade() else {
                        return;
                    };
                    AppHandle(shared).flush_task_progress(&task_id, execution_id);
                });
                record.flush = Some(flush.abort_handle());
            }
            return true;
        }
        record.snapshot.progress = Some(progress);
        record.last_published = now;
        if let Some(flush) = record.flush.take() {
            flush.abort();
        }
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
        true
    }

    fn flush_task_progress(&self, task_id: &TaskId, execution_id: u64) {
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task_id) else {
            return;
        };
        if record.execution_id != execution_id {
            return;
        }
        record.flush = None;
        if is_terminal_state(&record.snapshot.state)
            || !matches!(record.snapshot.state, TaskState::Running)
        {
            return;
        }
        record.last_published = Instant::now();
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
    }

    pub(crate) fn finish_task_execution(
        &self,
        task_id: &TaskId,
        execution_id: u64,
        terminal_state: TaskState,
    ) -> bool {
        let (committed, cleared_questions, cleared_approvals) = {
            let mut state = self.state();
            let Some(record) = state.tasks.tasks.get_mut(task_id) else {
                return false;
            };
            if record.execution_id != execution_id || is_terminal_state(&record.snapshot.state) {
                return false;
            }
            let label = task_state_label(&terminal_state);
            let retryable = retry_available(&terminal_state, &record.retry);
            if !retryable {
                record.retry = None;
            }
            record.snapshot.display.retryable = retryable;
            record.snapshot.display.finished_at = Some(std::time::Instant::now());
            record.snapshot.state = terminal_state;
            if let Some(flush) = record.flush.take() {
                flush.abort();
            }
            let snapshot = record.snapshot.clone();
            state.emit(AppEvent::TaskChanged { task: snapshot });
            let (questions, approvals) = clear_execution_interactions(&mut state, execution_id);
            logging::info!(task_id = %task_id, outcome = label, "app.task_finished");
            (true, questions, approvals)
        };
        for responder in cleared_questions {
            drop(responder.send(Err(app_error("app.request_expired"))));
        }
        for (responder, kind) in cleared_approvals {
            drop(responder.send(Err(approval_expired_error(kind))));
        }
        committed
    }

    pub(crate) fn cancel_task_execution(&self, task_id: &TaskId, execution_id: u64) -> bool {
        let (token, callback, cleared_questions, cleared_approvals) = {
            let mut state = self.state();
            let Some(record) = state.tasks.tasks.get_mut(task_id) else {
                return false;
            };
            if record.execution_id != execution_id {
                return false;
            }
            if is_terminal_state(&record.snapshot.state) || record.snapshot.cancellation_requested {
                return true;
            }
            let token = record.cancel_token.clone();
            let callback = record.on_cancel.clone();
            let was_queued = match record.snapshot.state {
                TaskState::Queued => true,
                TaskState::Running
                | TaskState::Succeeded
                | TaskState::Failed(_)
                | TaskState::Cancelled
                | TaskState::Interrupted
                | TaskState::ResultUnknown(_) => false,
            };
            record.snapshot.cancellation_requested = true;
            if was_queued {
                record.snapshot.state = TaskState::Cancelled;
                record.snapshot.display.retryable = false;
                record.snapshot.display.finished_at = Some(std::time::Instant::now());
                record.retry = None;
            }
            if is_terminal_state(&record.snapshot.state)
                && let Some(flush) = record.flush.take()
            {
                flush.abort();
            }
            let snapshot = record.snapshot.clone();
            state.emit(AppEvent::TaskChanged { task: snapshot });
            let (questions, approvals) = clear_execution_interactions(&mut state, execution_id);
            (Some(token), callback, questions, approvals)
        };
        if let Some(token) = token {
            token.cancel();
        }
        if let Some(callback) = callback {
            callback();
        }
        for responder in cleared_questions {
            drop(responder.send(Err(app_error("app.request_expired"))));
        }
        for (responder, kind) in cleared_approvals {
            drop(responder.send(Err(approval_expired_error(kind))));
        }
        true
    }

    pub(crate) fn make_task_handle<T: Send + 'static>(
        &self,
        registration: &RegisteredTask,
        result_rx: oneshot::Receiver<Result<T, AppError>>,
    ) -> TaskHandle<T> {
        let handle = self.clone();
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = Arc::new(move || {
            let _ = handle.cancel_task_execution(&task_id, execution_id);
        });
        let result = Box::pin(async move {
            result_rx
                .await
                .unwrap_or_else(|_| Err(app_error("app.worker_failed")))
        });
        TaskHandle {
            id: registration.task_id.clone(),
            cancel: Some(cancel),
            result: Some(result),
        }
    }

    pub(crate) fn register_question(
        &self,
        project_id: Option<u64>,
        project_summary: Option<ProjectSummary>,
        task_id: Option<TaskId>,
        execution_id: Option<u64>,
        request: QuestionRequest,
        validator: Option<QuestionValidator>,
    ) -> (
        QuestionId,
        oneshot::Receiver<Result<QuestionAnswer, AppError>>,
    ) {
        let id = QuestionId::from_host(Uuid::new_v4().to_string());
        let (responder, receiver) = oneshot::channel();
        let question = PendingQuestion {
            id: id.clone(),
            project: project_summary,
            task: task_id,
            request,
        };
        let mut state = self.state();
        state.tasks.pending_questions.insert(
            id.clone(),
            PendingQuestionRecord {
                project_id,
                execution_id,
                question,
                validator,
                responder,
            },
        );
        state.emit(AppEvent::QuestionChanged { id: id.clone() });
        (id, receiver)
    }

    pub(crate) fn remove_pending_question(&self, id: &QuestionId) {
        let removed = {
            let mut state = self.state();
            let removed = state.tasks.pending_questions.remove(id);
            if removed.is_some() {
                state.emit(AppEvent::QuestionChanged { id: id.clone() });
            }
            removed
        };
        if let Some(record) = removed {
            drop(record.responder.send(Err(app_error("app.request_expired"))));
        }
    }

    pub(crate) fn register_agent_approval(
        &self,
        project_id: Option<u64>,
        project_summary: Option<ProjectSummary>,
        task_id: Option<TaskId>,
        execution_id: Option<u64>,
        session: Option<SessionHandle>,
        request: ApprovalRequest,
    ) -> (
        ApprovalId,
        oneshot::Receiver<Result<ApprovalDecision, AppError>>,
    ) {
        let id = ApprovalId::from_host(Uuid::new_v4().to_string());
        let (responder, receiver) = oneshot::channel();
        let kind = approval_kind(&request);
        let approval = PendingApproval {
            id: id.clone(),
            project: project_summary,
            task: task_id,
            session,
            request,
        };
        let mut state = self.state();
        state.tasks.pending_approvals.insert(
            id.clone(),
            PendingApprovalRecord {
                project_id,
                execution_id,
                kind,
                approval,
                responder,
            },
        );
        state.emit(AppEvent::ApprovalChanged { id: id.clone() });
        (id, receiver)
    }

    pub(crate) fn remove_pending_agent_approval(&self, id: &ApprovalId) {
        let removed = {
            let mut state = self.state();
            let removed = state.tasks.pending_approvals.remove(id);
            if let Some(record) = removed.as_ref() {
                state.tasks.record_expired_approval(id.clone(), record.kind);
                state.emit(AppEvent::ApprovalChanged { id: id.clone() });
            }
            removed
        };
        if let Some(record) = removed {
            drop(
                record
                    .responder
                    .send(Err(approval_expired_error(record.kind))),
            );
        }
    }

    pub(crate) fn invalidate_project_interactions(&self, project_id: u64) {
        let (questions, approvals, cancel_tasks) = {
            let mut state = self.state();
            let question_ids: Vec<QuestionId> = state
                .tasks
                .pending_questions
                .iter()
                .filter(|(_, record)| record.project_id == Some(project_id))
                .map(|(id, _)| id.clone())
                .collect();
            let mut questions = Vec::new();
            for id in question_ids {
                if let Some(record) = state.tasks.pending_questions.remove(&id) {
                    state.emit(AppEvent::QuestionChanged { id });
                    questions.push(record.responder);
                }
            }
            let approval_ids: Vec<ApprovalId> = state
                .tasks
                .pending_approvals
                .iter()
                .filter(|(_, record)| record.project_id == Some(project_id))
                .map(|(id, _)| id.clone())
                .collect();
            let mut approvals = Vec::new();
            for id in approval_ids {
                if let Some(record) = state.tasks.pending_approvals.remove(&id) {
                    state.tasks.record_expired_approval(id.clone(), record.kind);
                    state.emit(AppEvent::ApprovalChanged { id });
                    approvals.push((record.responder, record.kind));
                }
            }
            let cancel_tasks: Vec<(TaskId, u64)> = state
                .tasks
                .tasks
                .iter()
                .filter(|(_, record)| {
                    record.project_id == Some(project_id)
                        && !is_terminal_state(&record.snapshot.state)
                })
                .map(|(id, record)| (id.clone(), record.execution_id))
                .collect();
            (questions, approvals, cancel_tasks)
        };
        for (task_id, execution_id) in cancel_tasks {
            let _ = self.cancel_task_execution(&task_id, execution_id);
        }
        for responder in questions {
            drop(responder.send(Err(app_error("app.request_expired"))));
        }
        for (responder, kind) in approvals {
            drop(responder.send(Err(approval_expired_error(kind))));
        }
        self.refresh_connector_approvals();
    }

    pub(crate) fn cancel_all_tasks_on_shutdown(&self) {
        let (questions, approvals, cancel_tasks) = {
            let mut state = self.state();
            let question_ids: Vec<QuestionId> =
                state.tasks.pending_questions.keys().cloned().collect();
            let mut questions = Vec::new();
            for id in question_ids {
                if let Some(record) = state.tasks.pending_questions.remove(&id) {
                    state.emit(AppEvent::QuestionChanged { id });
                    questions.push(record.responder);
                }
            }
            let approval_ids: Vec<ApprovalId> =
                state.tasks.pending_approvals.keys().cloned().collect();
            let mut approvals = Vec::new();
            for id in approval_ids {
                if let Some(record) = state.tasks.pending_approvals.remove(&id) {
                    state.tasks.record_expired_approval(id.clone(), record.kind);
                    state.emit(AppEvent::ApprovalChanged { id });
                    approvals.push((record.responder, record.kind));
                }
            }
            let cancel_tasks: Vec<(TaskId, u64)> = state
                .tasks
                .tasks
                .iter()
                .filter(|(_, record)| !is_terminal_state(&record.snapshot.state))
                .map(|(id, record)| (id.clone(), record.execution_id))
                .collect();
            (questions, approvals, cancel_tasks)
        };
        for responder in questions {
            drop(responder.send(Err(app_error("app.request_expired"))));
        }
        for (responder, kind) in approvals {
            drop(responder.send(Err(approval_expired_error(kind))));
        }
        for (task_id, execution_id) in cancel_tasks {
            let _ = self.cancel_task_execution(&task_id, execution_id);
        }
        self.clear_all_connector_approvals();
    }

    pub(crate) fn cancel_project_tasks(&self, project_id: u64) {
        let cancel_tasks: Vec<(TaskId, u64)> = {
            let state = self.state();
            state
                .tasks
                .tasks
                .iter()
                .filter(|(_, record)| {
                    record.project_id == Some(project_id)
                        && !is_terminal_state(&record.snapshot.state)
                })
                .map(|(id, record)| (id.clone(), record.execution_id))
                .collect()
        };
        for (task_id, execution_id) in cancel_tasks {
            let _ = self.cancel_task_execution(&task_id, execution_id);
        }
    }

    pub fn pending_question(&self, id: &QuestionId) -> Option<PendingQuestion> {
        self.state()
            .tasks
            .pending_questions
            .get(id)
            .map(|record| record.question.clone())
    }

    pub fn pending_approval(&self, id: &ApprovalId) -> Option<PendingApproval> {
        {
            let state = self.state();
            if let Some(record) = state.tasks.pending_approvals.get(id) {
                return Some(record.approval.clone());
            }
        }
        self.connector_pending_approvals()
            .into_iter()
            .find(|approval| approval.id() == id)
    }

    pub fn task(&self, task: &TaskId) -> Option<TaskSnapshot> {
        self.state().tasks.task(task)
    }

    pub(crate) fn set_task_result(
        &self,
        task_id: &TaskId,
        execution_id: u64,
        result: TaskResult,
    ) -> bool {
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task_id) else {
            return false;
        };
        if record.execution_id != execution_id || is_terminal_state(&record.snapshot.state) {
            return false;
        }
        record.snapshot.display.result = Some(result);
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
        true
    }

    pub fn retry(&self, task: &TaskId) -> Result<TaskId, AppError> {
        let (task_state, retry) = {
            let state = self.state();
            let Some(record) = state.tasks.tasks.get(task) else {
                return Err(app_error("app.task_not_found"));
            };
            if !record.snapshot.display.retryable {
                return Err(app_error("app.task_not_retryable"));
            }
            let current_project = state.project.as_ref().map(|project| project.id);
            if record.project_id.is_some() && record.project_id != current_project {
                return Err(app_error("app.task_not_retryable"));
            }
            let Some(retry) = record.retry.clone() else {
                return Err(app_error("app.task_not_retryable"));
            };
            (record.snapshot.state.clone(), retry)
        };
        match task_state {
            TaskState::Failed(_) | TaskState::Interrupted => {}
            TaskState::Queued
            | TaskState::Running
            | TaskState::Succeeded
            | TaskState::Cancelled
            | TaskState::ResultUnknown(_) => {
                return Err(app_error("app.task_not_retryable"));
            }
        }
        if !retry_inputs_available(&retry) {
            return Err(app_error("app.not_found"));
        }
        if !self.take_task_retry(task) {
            return Err(app_error("app.task_not_retryable"));
        }
        let result = match &retry {
            TaskRetryInput::AssetImport { sources, directory } => self
                .import_assets(sources.clone(), directory.clone())
                .map(|handle| handle.id().clone()),
        };
        if result.is_err() {
            self.restore_task_retry(task, retry);
        }
        result
    }

    fn take_task_retry(&self, task: &TaskId) -> bool {
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task) else {
            return false;
        };
        if record.retry.take().is_none() {
            return false;
        }
        record.snapshot.display.retryable = false;
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
        true
    }

    fn restore_task_retry(&self, task: &TaskId, retry: TaskRetryInput) {
        let mut state = self.state();
        let Some(record) = state.tasks.tasks.get_mut(task) else {
            return;
        };
        if record.retry.is_some() || record.snapshot.display.retryable {
            return;
        }
        record.retry = Some(retry);
        record.snapshot.display.retryable = retry_available(&record.snapshot.state, &record.retry);
        let snapshot = record.snapshot.clone();
        state.emit(AppEvent::TaskChanged { task: snapshot });
    }

    pub fn open_result(&self, task: &TaskId) -> Result<Option<TaskResult>, AppError> {
        let state = self.state();
        let Some(record) = state.tasks.tasks.get(task) else {
            return Err(app_error("app.task_not_found"));
        };
        match &record.snapshot.state {
            TaskState::Succeeded => {}
            TaskState::Queued
            | TaskState::Running
            | TaskState::Failed(_)
            | TaskState::Cancelled
            | TaskState::Interrupted
            | TaskState::ResultUnknown(_) => return Err(app_error("app.task_not_finished")),
        }
        let result = record.snapshot.display.result.clone();
        let opens_project_files = result.as_ref().is_some_and(|result| {
            result
                .media_items()
                .iter()
                .any(|media| matches!(media.path(), TaskResultPath::ProjectFile(_)))
        });
        let open_project_id = state.project.as_ref().map(|project| project.id);
        if opens_project_files && record.project_id != open_project_id {
            return Err(app_error("app.task_wrong_project"));
        }
        Ok(result)
    }

    pub fn open_project_id(&self) -> Option<u64> {
        self.state().project.as_ref().map(|project| project.id)
    }

    pub fn cancel(&self, task: &TaskId) -> Result<(), AppError> {
        let execution_id = {
            let state = self.state();
            let Some(record) = state.tasks.tasks.get(task) else {
                return Err(app_error("app.task_not_found"));
            };
            if is_terminal_state(&record.snapshot.state) {
                return Ok(());
            }
            record.execution_id
        };
        let _ = self.cancel_task_execution(task, execution_id);
        Ok(())
    }

    pub(crate) fn remove_tasks(&self, task_ids: &[TaskId]) -> usize {
        if task_ids.is_empty() {
            return 0;
        }
        let mut state = self.state();
        let mut removed = 0;
        for task_id in task_ids {
            if let Some(record) = state.tasks.tasks.remove(task_id) {
                state.tasks.order.retain(|id| id != task_id);
                if let Some(flush) = record.flush {
                    flush.abort();
                }
                state.emit(AppEvent::TaskRemoved {
                    task: task_id.clone(),
                });
                removed += 1;
            }
        }
        removed
    }

    pub fn clear_finished_tasks(&self) -> usize {
        let mut state = self.state();
        let removed: HashSet<TaskId> = state
            .tasks
            .tasks
            .iter()
            .filter(|(_, record)| is_clearable_state(&record.snapshot.state))
            .map(|(id, _)| id.clone())
            .collect();
        if removed.is_empty() {
            return 0;
        }
        state.tasks.tasks.retain(|id, _| !removed.contains(id));
        state.tasks.order.retain(|id| !removed.contains(id));
        let count = removed.len();
        state.emit(AppEvent::TasksCleared);
        logging::info!(count, "app.tasks_cleared");
        count
    }

    pub fn answer_question(&self, id: QuestionId, answer: QuestionAnswer) -> Result<(), AppError> {
        let validator = {
            let mut state = self.state();
            let current_project_id = state.project.as_ref().map(|project| project.id);
            let Some(record) = state.tasks.pending_questions.get(&id) else {
                return Err(app_error("app.request_expired"));
            };
            if record.project_id.is_some() && record.project_id != current_project_id {
                if let Some(removed) = state.tasks.pending_questions.remove(&id) {
                    state.emit(AppEvent::QuestionChanged { id });
                    drop(
                        removed
                            .responder
                            .send(Err(app_error("app.request_expired"))),
                    );
                }
                return Err(app_error("app.request_expired"));
            }
            record.validator.clone()
        };
        if let Some(validator) = validator {
            validator(&answer)?;
        }
        let responder = {
            let mut state = self.state();
            let current_project_id = state.project.as_ref().map(|project| project.id);
            let Some(record) = state.tasks.pending_questions.get(&id) else {
                return Err(app_error("app.request_expired"));
            };
            if record.project_id.is_some() && record.project_id != current_project_id {
                if let Some(removed) = state.tasks.pending_questions.remove(&id) {
                    state.emit(AppEvent::QuestionChanged { id });
                    drop(
                        removed
                            .responder
                            .send(Err(app_error("app.request_expired"))),
                    );
                }
                return Err(app_error("app.request_expired"));
            }
            let Some(record) = state.tasks.pending_questions.remove(&id) else {
                return Err(app_error("app.request_expired"));
            };
            state.emit(AppEvent::QuestionChanged { id });
            record.responder
        };
        if responder.send(Ok(answer)).is_err() {
            return Err(app_error("app.request_expired"));
        }
        Ok(())
    }

    pub fn skip_question(&self, id: QuestionId) -> Result<(), AppError> {
        let responder = {
            let mut state = self.state();
            let current_project_id = state.project.as_ref().map(|project| project.id);
            let Some(record) = state.tasks.pending_questions.get(&id) else {
                return Err(app_error("app.request_expired"));
            };
            if record.project_id.is_some() && record.project_id != current_project_id {
                if let Some(removed) = state.tasks.pending_questions.remove(&id) {
                    state.emit(AppEvent::QuestionChanged { id });
                    drop(
                        removed
                            .responder
                            .send(Err(app_error("app.request_expired"))),
                    );
                }
                return Err(app_error("app.request_expired"));
            }
            let Some(record) = state.tasks.pending_questions.remove(&id) else {
                return Err(app_error("app.request_expired"));
            };
            state.emit(AppEvent::QuestionChanged { id });
            record.responder
        };
        let mut values = serde_json::Map::new();
        values.insert("skipped".to_owned(), serde_json::Value::Bool(true));
        if responder.send(Ok(QuestionAnswer { values })).is_err() {
            return Err(app_error("app.request_expired"));
        }
        Ok(())
    }

    pub fn answer_approval(
        &self,
        id: ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        enum Lookup {
            Pending(ApprovalResponder, ApprovalKind),
            Expired(ApprovalKind),
            Connector,
        }
        let lookup = {
            let mut state = self.state();
            let current_project_id = state.project.as_ref().map(|project| project.id);
            if let Some(record) = state.tasks.pending_approvals.get(&id) {
                let kind = record.kind;
                if record.project_id.is_some() && record.project_id != current_project_id {
                    if let Some(removed) = state.tasks.pending_approvals.remove(&id) {
                        state.tasks.record_expired_approval(id.clone(), kind);
                        state.emit(AppEvent::ApprovalChanged { id: id.clone() });
                        drop(removed.responder.send(Err(approval_expired_error(kind))));
                    }
                    Lookup::Expired(kind)
                } else if let Some(removed) = state.tasks.pending_approvals.remove(&id) {
                    state.tasks.record_expired_approval(id.clone(), kind);
                    state.emit(AppEvent::ApprovalChanged { id: id.clone() });
                    Lookup::Pending(removed.responder, kind)
                } else {
                    Lookup::Expired(kind)
                }
            } else if state.tasks.expired_agent_approvals.contains(&id) {
                Lookup::Expired(ApprovalKind::Agent)
            } else if state.tasks.expired_generation_approvals.contains(&id) {
                Lookup::Expired(ApprovalKind::GenerationCost)
            } else {
                Lookup::Connector
            }
        };
        match lookup {
            Lookup::Pending(responder, kind) => {
                responder
                    .send(Ok(decision))
                    .map_err(|_| approval_expired_error(kind))?;
                Ok(())
            }
            Lookup::Expired(kind) => Err(approval_expired_error(kind)),
            Lookup::Connector => self.answer_connector_approval_sync(id, decision),
        }
    }

    pub fn agent_session_approval_policy(&self, session: &SessionHandle) -> AgentApprovalPolicy {
        AgentManager::for_handle(self)
            .map(|manager| manager.runtime().session_approval_policy(session))
            .unwrap_or_default()
    }

    pub fn set_agent_session_approval_policy(
        &self,
        session: &SessionHandle,
        policy: AgentApprovalPolicy,
    ) -> Result<(), AppError> {
        let manager = AgentManager::for_handle(self)?;
        manager
            .runtime()
            .set_session_approval_policy(session, policy);
        Ok(())
    }

    pub fn approve_all_sandboxed_for_session(&self, id: ApprovalId) -> Result<(), AppError> {
        let session = {
            let state = self.state();
            let current_project_id = state.project.as_ref().map(|project| project.id);
            let Some(record) = state.tasks.pending_approvals.get(&id) else {
                return Err(AgentError::ApprovalInvalid.into());
            };
            if record.project_id.is_some() && record.project_id != current_project_id {
                return Err(approval_expired_error(record.kind));
            }
            match record.approval.request() {
                ApprovalRequest::AgentCommand { approval } if !approval.unsandboxed => record
                    .approval
                    .session()
                    .cloned()
                    .ok_or_else(|| app_error("app.invalid_approval_decision"))?,
                ApprovalRequest::ProcessLaunch { .. }
                | ApprovalRequest::NonLoopbackHttp { .. }
                | ApprovalRequest::BundleInstall { .. }
                | ApprovalRequest::BundleRemoval { .. }
                | ApprovalRequest::RuntimeProbe { .. }
                | ApprovalRequest::AgentCommand { .. }
                | ApprovalRequest::AgentPatch { .. }
                | ApprovalRequest::AgentPluginTool { .. }
                | ApprovalRequest::SemanticGenerationGate { .. } => {
                    return Err(app_error("app.invalid_approval_decision"));
                }
            }
        };
        let manager = AgentManager::for_handle(self)?;
        self.answer_approval(id, ApprovalDecision::Approve)?;
        manager.runtime().allow_sandboxed_commands(&session);
        Ok(())
    }
}

fn clear_execution_interactions(
    state: &mut State,
    execution_id: u64,
) -> (
    Vec<QuestionResponder>,
    Vec<(ApprovalResponder, ApprovalKind)>,
) {
    let question_ids: Vec<QuestionId> = state
        .tasks
        .pending_questions
        .iter()
        .filter(|(_, record)| record.execution_id == Some(execution_id))
        .map(|(id, _)| id.clone())
        .collect();
    let mut questions = Vec::new();
    for id in question_ids {
        if let Some(record) = state.tasks.pending_questions.remove(&id) {
            state.emit(AppEvent::QuestionChanged { id });
            questions.push(record.responder);
        }
    }
    let approval_ids: Vec<ApprovalId> = state
        .tasks
        .pending_approvals
        .iter()
        .filter(|(_, record)| record.execution_id == Some(execution_id))
        .map(|(id, _)| id.clone())
        .collect();
    let mut approvals = Vec::new();
    for id in approval_ids {
        if let Some(record) = state.tasks.pending_approvals.remove(&id) {
            state.tasks.record_expired_approval(id.clone(), record.kind);
            state.emit(AppEvent::ApprovalChanged { id });
            approvals.push((record.responder, record.kind));
        }
    }
    (questions, approvals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn allow_all_sandboxed_answers_the_approval_and_sets_the_session_policy() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "allow-all").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        let (aid, arx) = handle.register_agent_approval(
            None,
            None,
            None,
            None,
            Some(session.clone()),
            ApprovalRequest::AgentCommand {
                approval: CommandApproval::new("call-cmd", vec!["make".into()], "."),
            },
        );
        handle
            .approve_all_sandboxed_for_session(aid)
            .expect("allow all");
        assert_eq!(
            arx.await.expect("arx").expect("decision"),
            ApprovalDecision::Approve
        );
        assert!(handle.session_auto_approves_sandboxed(&session));
        handle
            .revoke_sandboxed_auto_approval(&session)
            .expect("revoke");
        assert!(!handle.session_auto_approves_sandboxed(&session));
    }

    #[tokio::test]
    async fn session_approval_policy_supports_all_three_tiers() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "approval-policy").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        assert_eq!(
            handle.agent_session_approval_policy(&session),
            AgentApprovalPolicy::AskForApproval
        );
        handle
            .set_agent_session_approval_policy(&session, AgentApprovalPolicy::ApproveForMe)
            .expect("approve for me");
        assert_eq!(
            handle.agent_session_approval_policy(&session),
            AgentApprovalPolicy::ApproveForMe
        );
        assert!(handle.session_auto_approves_sandboxed(&session));
        handle
            .set_agent_session_approval_policy(&session, AgentApprovalPolicy::FullAccess)
            .expect("full access");
        assert_eq!(
            handle.agent_session_approval_policy(&session),
            AgentApprovalPolicy::FullAccess
        );
        assert!(handle.session_auto_approves_sandboxed(&session));
        handle
            .set_agent_session_approval_policy(&session, AgentApprovalPolicy::AskForApproval)
            .expect("ask for approval");
        assert_eq!(
            handle.agent_session_approval_policy(&session),
            AgentApprovalPolicy::AskForApproval
        );
        assert!(!handle.session_auto_approves_sandboxed(&session));
    }

    #[tokio::test]
    async fn allow_all_sandboxed_refuses_an_unsandboxed_command_without_answering_it() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "allow-all-unsandboxed").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        let (aid, arx) = handle.register_agent_approval(
            None,
            None,
            None,
            None,
            Some(session.clone()),
            ApprovalRequest::AgentCommand {
                approval: CommandApproval::new("call-cmd", vec!["make".into()], ".")
                    .with_unsandboxed(true),
            },
        );
        let error = handle
            .approve_all_sandboxed_for_session(aid.clone())
            .expect_err("an unsandboxed command cannot be approved for the session");
        assert_eq!(error.code().as_str(), "app.invalid_approval_decision");
        assert!(!handle.session_auto_approves_sandboxed(&session));
        handle
            .answer_approval(aid, ApprovalDecision::Deny)
            .expect("the unsandboxed approval is still pending");
        assert_eq!(
            arx.await.expect("receiver").expect("decision"),
            ApprovalDecision::Deny
        );
    }

    #[tokio::test]
    async fn allow_all_sandboxed_refuses_a_patch_approval() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "allow-all-patch").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        let (aid, arx) = handle.register_agent_approval(
            None,
            None,
            None,
            None,
            Some(session.clone()),
            ApprovalRequest::AgentPatch {
                approval: PatchApproval::new("call-patch", Vec::new()),
            },
        );
        let error = handle
            .approve_all_sandboxed_for_session(aid.clone())
            .expect_err("a patch approval cannot be approved for the session");
        assert_eq!(error.code().as_str(), "app.invalid_approval_decision");
        assert!(!handle.session_auto_approves_sandboxed(&session));
        handle
            .answer_approval(aid, ApprovalDecision::Deny)
            .expect("the patch approval is still pending");
        assert_eq!(
            arx.await.expect("receiver").expect("decision"),
            ApprovalDecision::Deny
        );
    }

    #[tokio::test]
    async fn allow_all_sandboxed_does_not_set_the_policy_for_a_settled_approval() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "allow-all-settled").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        let (aid, arx) = handle.register_agent_approval(
            None,
            None,
            None,
            None,
            Some(session.clone()),
            ApprovalRequest::AgentCommand {
                approval: CommandApproval::new("call-cmd", vec!["make".into()], "."),
            },
        );
        handle
            .answer_approval(aid.clone(), ApprovalDecision::Deny)
            .expect("deny");
        assert_eq!(
            arx.await.expect("receiver").expect("decision"),
            ApprovalDecision::Deny
        );
        let error = handle
            .approve_all_sandboxed_for_session(aid)
            .expect_err("a settled approval cannot enable the session policy");
        assert_eq!(error.code().as_str(), "agent.approval_invalid");
        assert!(!handle.session_auto_approves_sandboxed(&session));
    }

    #[tokio::test]
    async fn closing_a_session_clears_its_sandboxed_auto_approval() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project = create_test_project(&handle, &temp, "allow-all-close").await;
        handle
            .open_project(ProjectLocation::new(project))
            .await
            .expect("open project");
        let session = handle.create_agent_session().await.expect("session");
        let (aid, arx) = handle.register_agent_approval(
            None,
            None,
            None,
            None,
            Some(session.clone()),
            ApprovalRequest::AgentCommand {
                approval: CommandApproval::new("call-cmd", vec!["make".into()], "."),
            },
        );
        handle
            .approve_all_sandboxed_for_session(aid)
            .expect("allow all");
        assert_eq!(
            arx.await.expect("receiver").expect("decision"),
            ApprovalDecision::Approve
        );
        assert!(handle.session_auto_approves_sandboxed(&session));
        let manager = AgentManager::for_handle(&handle).expect("manager");
        manager
            .runtime()
            .close_session(&session)
            .await
            .expect("close session");
        assert!(!handle.session_auto_approves_sandboxed(&session));
    }

    async fn create_test_project(
        handle: &AppHandle,
        temp: &tempfile::TempDir,
        name: &str,
    ) -> std::path::PathBuf {
        let directory = temp.path().join(name);
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory.clone(), name))
            .await
            .expect("create semantic project");
        directory
    }

    async fn test_app(temp: &tempfile::TempDir) -> (App, AppHandle) {
        let data = temp.path().join("data");
        let install = temp.path().join("install");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&install).expect("install");
        let log_config = LogConfig::new(temp.path().join("logs"), "0.1.0");
        let config = AppConfig::new(data, install, log_config)
            .with_runtime(tokio::runtime::Handle::current());
        let app = App::start(config, PlatformPorts::default())
            .await
            .expect("start app");
        let handle = app.handle();
        (app, handle)
    }

    #[tokio::test]
    async fn queued_cancel_and_terminal_races_preserve_first_terminal_state() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let (_, mut events) = handle.subscribe();

        let queued_id = TaskId::new();
        let queued = handle.register_task(queued_id.clone(), None, TaskState::Queued, None);
        assert!(matches!(
            handle.task(&queued_id).expect("queued").state(),
            TaskState::Queued
        ));
        handle.cancel(&queued_id).expect("cancel queued");
        assert!(matches!(
            handle.task(&queued_id).expect("cancelled").state(),
            TaskState::Cancelled
        ));
        assert!(!handle.finish_task_execution(
            &queued_id,
            queued.execution_id,
            TaskState::Succeeded
        ));
        handle.cancel(&queued_id).expect("idempotent cancel");

        let mut cancelled_count = 0usize;
        while let Ok(Some(AppEventDelivery::Event { event, .. })) =
            tokio::time::timeout(Duration::from_millis(50), events.next()).await
        {
            if let AppEvent::TaskChanged { task } = event
                && task.id() == &queued_id
                && matches!(task.state(), TaskState::Cancelled)
            {
                cancelled_count += 1;
            }
        }
        assert_eq!(cancelled_count, 1);

        let race_ok_id = TaskId::new();
        let race_ok = handle.register_task(race_ok_id.clone(), None, TaskState::Running, None);
        assert!(handle.finish_task_execution(
            &race_ok_id,
            race_ok.execution_id,
            TaskState::Succeeded
        ));
        handle.cancel(&race_ok_id).expect("cancel after succeeded");
        assert!(matches!(
            handle.task(&race_ok_id).expect("succeeded").state(),
            TaskState::Succeeded
        ));

        let race_err_id = TaskId::new();
        let race_err = handle.register_task(race_err_id.clone(), None, TaskState::Running, None);
        assert!(handle.finish_task_execution(
            &race_err_id,
            race_err.execution_id,
            TaskState::Failed(app_error("app.worker_failed")),
        ));
        handle.cancel(&race_err_id).expect("cancel after failed");
        assert!(matches!(
            handle.task(&race_err_id).expect("failed").state(),
            TaskState::Failed(_)
        ));
    }

    #[tokio::test]
    async fn resumed_task_isolates_old_handle_cancellation_and_late_updates() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();

        let first = handle.register_task(task_id.clone(), None, TaskState::Running, None);
        let (tx1, rx1) = oneshot::channel::<Result<&'static str, AppError>>();
        let first_handle = handle.make_task_handle(&first, rx1);
        assert!(handle.finish_task_execution(
            &task_id,
            first.execution_id,
            TaskState::ResultUnknown(app_error("providers.result_unknown")),
        ));
        drop(tx1.send(Err(app_error("providers.result_unknown"))));

        let second = handle.register_task(task_id.clone(), None, TaskState::Running, None);
        first_handle.cancel();
        assert!(!second.cancel.is_cancelled());
        assert!(
            !handle.update_task_progress(
                &task_id,
                first.execution_id,
                TaskProgress::new(task_id.clone())
                    .with_completed(1)
                    .with_total(2),
            )
        );
        assert!(!handle.finish_task_execution(&task_id, first.execution_id, TaskState::Cancelled));
        assert!(matches!(
            handle.task(&task_id).expect("second running").state(),
            TaskState::Running
        ));

        let first_result = first_handle.result().await.expect_err("first terminal");
        assert_eq!(first_result.code().as_str(), "providers.result_unknown");

        assert!(handle.finish_task_execution(&task_id, second.execution_id, TaskState::Succeeded));
        assert!(matches!(
            handle.task(&task_id).expect("second succeeded").state(),
            TaskState::Succeeded
        ));
    }

    #[tokio::test]
    async fn lagged_subscriber_resyncs_snapshot_and_interactions() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let (_initial, mut slow_events) = handle.subscribe();

        let task_id = TaskId::new();
        let reg = handle.register_task(task_id.clone(), None, TaskState::Running, None);
        for _ in 0..300u64 {
            handle.register_task(TaskId::new(), None, TaskState::Running, None);
        }

        let approval_req = ApprovalRequest::AgentCommand {
            approval: CommandApproval::new("call-1", vec!["ls".into()], "."),
        };
        let (approval_id, approval_rx) = handle.register_agent_approval(
            None,
            None,
            Some(task_id.clone()),
            Some(reg.execution_id),
            None,
            approval_req,
        );

        let mut saw_resync = false;
        while let Some(delivery) = slow_events.next().await {
            if matches!(delivery, AppEventDelivery::ResyncRequired) {
                saw_resync = true;
                break;
            }
        }
        assert!(saw_resync);

        let (resync_snapshot, _fresh_events) = handle.subscribe();
        assert!(
            resync_snapshot
                .tasks()
                .iter()
                .any(|task| task.id() == &task_id)
        );
        assert!(
            resync_snapshot
                .pending_approvals()
                .iter()
                .any(|pending| pending.id() == &approval_id)
        );

        handle
            .answer_approval(approval_id.clone(), ApprovalDecision::Abort)
            .expect("abort decision");
        assert_eq!(
            approval_rx.await.expect("approval rx").expect("decision"),
            ApprovalDecision::Abort
        );
        let duplicate = handle
            .answer_approval(approval_id, ApprovalDecision::Approve)
            .expect_err("duplicate approval");
        assert_eq!(duplicate.code().as_str(), "agent.approval_invalid");
    }

    #[test]
    fn display_names_are_trimmed_and_capped() {
        assert_eq!(display_task_name("  Draw a cat  ".to_owned()), "Draw a cat");
        let long = "x".repeat(200);
        assert_eq!(display_task_name(long).chars().count(), 120);
    }

    #[tokio::test]
    async fn failed_tasks_retry_with_their_original_inputs() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let descriptor =
            TaskDescriptor::new(TaskType::AssetImport).with_retry(TaskRetryInput::AssetImport {
                sources: Vec::new(),
                directory: AssetPath::root(),
            });
        let registration =
            handle.register_task_with(task_id.clone(), None, TaskState::Running, descriptor, None);
        assert!(!handle.task(&task_id).expect("task").retryable());
        handle.finish_task_execution(
            &task_id,
            registration.execution_id,
            TaskState::Failed(app_error("app.worker_failed")),
        );
        let failed = handle.task(&task_id).expect("failed task");
        assert!(failed.retryable());
        let retried = handle.retry(&task_id).expect("retry");
        assert_ne!(retried, task_id);
        handle.cancel(&retried).expect("cancel retried task");
    }

    #[tokio::test]
    async fn retry_consumes_the_original_inputs_once() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let descriptor =
            TaskDescriptor::new(TaskType::AssetImport).with_retry(TaskRetryInput::AssetImport {
                sources: Vec::new(),
                directory: AssetPath::root(),
            });
        let registration =
            handle.register_task_with(task_id.clone(), None, TaskState::Running, descriptor, None);
        handle.finish_task_execution(
            &task_id,
            registration.execution_id,
            TaskState::Failed(app_error("app.worker_failed")),
        );
        let retried = handle.retry(&task_id).expect("retry");
        assert!(!handle.task(&task_id).expect("task").retryable());
        let error = handle.retry(&task_id).expect_err("second retry rejected");
        assert_eq!(error.code().as_str(), "app.task_not_retryable");
        handle.cancel(&retried).expect("cancel retried task");
    }

    #[tokio::test]
    async fn retry_reports_a_missing_import_source_without_consuming_the_inputs() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let descriptor =
            TaskDescriptor::new(TaskType::AssetImport).with_retry(TaskRetryInput::AssetImport {
                sources: vec![temp.path().join("missing.png")],
                directory: AssetPath::root(),
            });
        let registration =
            handle.register_task_with(task_id.clone(), None, TaskState::Running, descriptor, None);
        handle.finish_task_execution(
            &task_id,
            registration.execution_id,
            TaskState::Failed(app_error("app.worker_failed")),
        );
        let error = handle.retry(&task_id).expect_err("missing source");
        assert_eq!(error.code().as_str(), "app.not_found");
        assert!(handle.task(&task_id).expect("task").retryable());
    }

    #[tokio::test]
    async fn tasks_registered_in_a_terminal_state_have_a_frozen_elapsed() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let registration = handle.register_task(TaskId::new(), None, TaskState::Succeeded, None);
        let snapshot = handle.task(&registration.task_id).expect("finished task");
        let later = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        assert_eq!(snapshot.elapsed(later), std::time::Duration::ZERO);
    }

    #[tokio::test]
    async fn clearing_finished_tasks_removes_completed_rows_and_notifies_subscribers() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let running = handle.register_task(TaskId::new(), None, TaskState::Running, None);
        let queued = handle.register_task(TaskId::new(), None, TaskState::Queued, None);
        let succeeded = handle.register_task(TaskId::new(), None, TaskState::Succeeded, None);
        let failed = handle.register_task(
            TaskId::new(),
            None,
            TaskState::Failed(app_error("app.worker_failed")),
            None,
        );
        let cancelled = handle.register_task(TaskId::new(), None, TaskState::Cancelled, None);
        let unknown = handle.register_task(
            TaskId::new(),
            None,
            TaskState::ResultUnknown(app_error("providers.result_unknown")),
            None,
        );
        let (_, mut events) = handle.subscribe();

        assert_eq!(handle.clear_finished_tasks(), 3);
        assert!(handle.task(&running.task_id).is_some());
        assert!(handle.task(&queued.task_id).is_some());
        assert!(handle.task(&succeeded.task_id).is_none());
        assert!(handle.task(&failed.task_id).is_none());
        assert!(handle.task(&cancelled.task_id).is_none());
        assert!(handle.task(&unknown.task_id).is_some());
        assert_eq!(handle.clear_finished_tasks(), 0);

        let (snapshot, _) = handle.subscribe();
        let remaining: Vec<&TaskId> = snapshot.tasks().iter().map(|task| task.id()).collect();
        assert_eq!(
            remaining,
            vec![&running.task_id, &queued.task_id, &unknown.task_id]
        );

        let mut cleared = 0usize;
        while let Ok(Some(AppEventDelivery::Event { event, .. })) =
            tokio::time::timeout(Duration::from_millis(50), events.next()).await
        {
            if matches!(event, AppEvent::TasksCleared) {
                cleared += 1;
            }
        }
        assert_eq!(cleared, 1);
    }

    #[tokio::test]
    async fn retry_rejects_tasks_without_original_inputs() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let registration = handle.register_task(task_id.clone(), None, TaskState::Running, None);
        handle.finish_task_execution(
            &task_id,
            registration.execution_id,
            TaskState::Failed(app_error("app.worker_failed")),
        );
        let error = handle.retry(&task_id).expect_err("retry unavailable");
        assert_eq!(error.code().as_str(), "app.task_not_retryable");
    }

    #[tokio::test]
    async fn open_result_returns_only_a_finished_tasks_media() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let registration = handle.register_task(task_id.clone(), None, TaskState::Running, None);
        let outcome = TaskResult::media(vec![TaskResultMedia::asset(
            AssetPath::parse("images/generated.png").expect("asset path"),
            AssetType::Image,
        )]);
        assert!(handle.set_task_result(&task_id, registration.execution_id, outcome));
        assert_eq!(
            handle
                .open_result(&task_id)
                .expect_err("running task has no openable result")
                .code()
                .as_str(),
            "app.task_not_finished"
        );
        handle.finish_task_execution(&task_id, registration.execution_id, TaskState::Succeeded);
        let result = handle
            .open_result(&task_id)
            .expect("open result")
            .expect("media result");
        assert_eq!(result.media_items().len(), 1);
        assert_eq!(result.media_items()[0].asset_type(), AssetType::Image);
    }

    #[tokio::test]
    async fn open_result_rejects_project_files_from_another_project() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let project_a = create_test_project(&handle, &temp, "project-a").await;
        let project_b = create_test_project(&handle, &temp, "project-b").await;
        handle
            .open_project(ProjectLocation::new(project_a))
            .await
            .expect("open a");
        let project_a_id = handle.state().project().expect("project a").id;
        let task_id = TaskId::new();
        let registration = handle.register_task(
            task_id.clone(),
            Some(project_a_id),
            TaskState::Running,
            None,
        );
        let outcome = TaskResult::media(vec![TaskResultMedia::project_file(
            WorkspacePath::parse("images/generated.png").expect("workspace path"),
            AssetType::Image,
        )]);
        assert!(handle.set_task_result(&task_id, registration.execution_id, outcome));
        handle.finish_task_execution(&task_id, registration.execution_id, TaskState::Succeeded);
        assert_eq!(
            handle
                .open_result(&task_id)
                .expect("same project result")
                .expect("media result")
                .media_items()
                .len(),
            1
        );
        handle
            .open_project(ProjectLocation::new(project_b))
            .await
            .expect("open b");
        assert_eq!(
            handle
                .open_result(&task_id)
                .expect_err("other project result")
                .code()
                .as_str(),
            "app.task_wrong_project"
        );
    }

    #[tokio::test]
    async fn resuming_a_task_keeps_its_display_metadata() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;
        let task_id = TaskId::new();
        let descriptor = TaskDescriptor::new(TaskType::CanvasRun).named("Canvas");
        let first =
            handle.register_task_with(task_id.clone(), None, TaskState::Running, descriptor, None);
        handle.finish_task_execution(&task_id, first.execution_id, TaskState::Interrupted);
        let second = handle.register_task(task_id.clone(), None, TaskState::Queued, None);
        let snapshot = handle.task(&task_id).expect("resumed task");
        assert_eq!(snapshot.name(), "Canvas");
        assert_eq!(snapshot.task_type(), TaskType::CanvasRun);
        assert!(!snapshot.retryable());
        handle.cancel(&task_id).expect("cancel resumed");
        assert!(second.execution_id > first.execution_id);
    }

    #[tokio::test]
    async fn approval_project_switch_invalidation_and_duplicate_rejection() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;

        let project_a = create_test_project(&handle, &temp, "project-a").await;
        let project_b = create_test_project(&handle, &temp, "project-b").await;
        handle
            .open_project(ProjectLocation::new(project_a))
            .await
            .expect("open a");
        let project_a_id = handle.state().project().expect("project a").id;

        let (aid, arx) = handle.register_agent_approval(
            Some(project_a_id),
            None,
            None,
            None,
            None,
            ApprovalRequest::AgentCommand {
                approval: CommandApproval::new("call-cmd", vec!["echo".into()], "."),
            },
        );
        handle
            .answer_approval(aid.clone(), ApprovalDecision::Approve)
            .expect("approve");
        assert_eq!(
            arx.await.expect("arx").expect("decision"),
            ApprovalDecision::Approve
        );
        let duplicate = handle
            .answer_approval(aid, ApprovalDecision::Deny)
            .expect_err("duplicate");
        assert_eq!(duplicate.code().as_str(), "agent.approval_invalid");

        let (stale_aid, stale_arx) = handle.register_agent_approval(
            Some(project_a_id),
            None,
            None,
            None,
            None,
            ApprovalRequest::AgentPatch {
                approval: PatchApproval::new("call-p", vec![]),
            },
        );
        handle
            .open_project(ProjectLocation::new(project_b))
            .await
            .expect("open b");

        assert_eq!(
            stale_arx
                .await
                .expect("stale a")
                .expect_err("invalid")
                .code()
                .as_str(),
            "agent.approval_invalid"
        );
        assert_eq!(
            handle
                .answer_approval(stale_aid, ApprovalDecision::Approve)
                .expect_err("invalid after switch")
                .code()
                .as_str(),
            "agent.approval_invalid"
        );
    }

    #[tokio::test]
    async fn skip_question_settles_a_required_question_without_answering_it() {
        let temp = tempfile::tempdir().expect("temp");
        let (_app, handle) = test_app(&temp).await;

        let request = QuestionRequest::new(
            RunId::new(),
            SessionHandle::for_snapshot(),
            "Input",
            "Choose one",
        );
        let validator: QuestionValidator = Arc::new(|answer| {
            if answer.values.get("decision").is_some() {
                Ok(())
            } else {
                Err(app_error("agent.question_invalid"))
            }
        });
        let (id, receiver) =
            handle.register_question(None, None, None, None, request, Some(validator));
        handle.skip_question(id.clone()).expect("skip");
        let answer = receiver.await.expect("receiver").expect("skipped answer");
        assert_eq!(
            answer.values.get("skipped"),
            Some(&serde_json::Value::Bool(true))
        );
        assert!(handle.pending_question(&id).is_none());
        let duplicate = handle
            .skip_question(id)
            .expect_err("skipped questions expire");
        assert_eq!(duplicate.code().as_str(), "app.request_expired");
    }
}
