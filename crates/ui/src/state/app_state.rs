use std::collections::HashMap;
use std::sync::Arc;

use app::{
    AppError, AppEvent, AppEventDelivery, AppHandle, AppSnapshot, ApprovalId, CanvasChange,
    CanvasId, CanvasSaveState, ExternalFileChange, PendingApproval, PendingQuestion,
    ProjectSummary, SemanticSnapshot, TaskSnapshot, UpdateStatus, WorkspacePath,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelSummary {
    Disabled,
    Idle,
    Running,
    Downloading { percent: u8 },
}

#[derive(Clone, Debug)]
pub enum AppStateEvent {
    SnapshotReplaced,
    ProjectChanged,
    ProjectsListChanged,
    CanvasChanged {
        canvas: CanvasId,
        change: CanvasChange,
    },
    CanvasSaveStateChanged {
        canvas: CanvasId,
    },
    DocumentChanged,
    NodeRunBatchUpdated {
        canvas: CanvasId,
        nodes: Vec<app::NodeId>,
    },
    TasksUpdated,
    PendingInteractionsUpdated,
    ExternalChange {
        path: WorkspacePath,
        change: Option<ExternalFileChange>,
    },
    CapabilitiesChanged,
    LocalModelsChanged,
    SettingsChanged,
    UpdateChanged,
    RepositoryChanged,
    TrashChanged,
}

pub struct AppState {
    handle: AppHandle,
    snapshot: AppSnapshot,
    project: Option<ProjectSummary>,
    projects: Vec<ProjectSummary>,
    tasks: Vec<TaskSnapshot>,
    approvals: Vec<PendingApproval>,
    questions: Vec<PendingQuestion>,
    canvas_saves: HashMap<CanvasId, CanvasSaveState>,
    document_saves: HashMap<app::DocumentId, app::DocumentSaveState>,
    local_model: LocalModelSummary,
    asr_ready: bool,
    semantic_snapshot: Option<Arc<SemanticSnapshot>>,
    semantic_candidates: HashMap<app::SymbolId, Vec<app::CandidateTake>>,
    resync_count: u64,
    update_status: UpdateStatus,
    queue: Vec<AppEventDelivery>,
    flush_scheduled: bool,
    generation: u64,
    last_error: Option<AppError>,
    notifications: u64,
}

impl AppState {
    pub fn new(handle: AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self {
        let (snapshot, events) = handle.subscribe();
        let tasks = {
            let mut tasks = snapshot.tasks().to_vec();
            prune_finished_tasks(&mut tasks);
            tasks
        };
        let mut state = Self {
            handle: handle.clone(),
            project: snapshot.project().cloned(),
            projects: Vec::new(),
            tasks,
            approvals: snapshot.pending_approvals().to_vec(),
            questions: snapshot.pending_questions().to_vec(),
            canvas_saves: snapshot
                .canvases()
                .iter()
                .map(|save| (*save.canvas(), save.clone()))
                .collect(),
            document_saves: snapshot
                .documents()
                .iter()
                .map(|save| (*save.document(), save.clone()))
                .collect(),
            local_model: LocalModelSummary::Disabled,
            asr_ready: false,
            semantic_snapshot: handle.semantic_snapshot().ok(),
            semantic_candidates: HashMap::new(),
            resync_count: 0,
            update_status: handle.update_status(),
            snapshot,
            queue: Vec::new(),
            flush_scheduled: false,
            generation: 0,
            last_error: None,
            notifications: 0,
        };
        state.start_pump(events, cx);
        state.refresh_projects(cx);
        state
    }

    fn start_pump(&self, mut events: app::AppEvents, cx: &mut gpui_kit::Context<Self>) {
        let generation = self.generation;
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        cx.spawn(async move |_this, _cx| {
            while let Some(delivery) = events.next().await {
                if sender.send(delivery).is_err() {
                    break;
                }
            }
        })
        .detach();
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            while let Some(delivery) = receiver.recv().await {
                let Some(this) = weak.upgrade() else {
                    break;
                };
                let alive = this.update(cx, |state, cx| {
                    if state.generation != generation {
                        return false;
                    }
                    state.receive(delivery, cx);
                    true
                });
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn receive(&mut self, delivery: AppEventDelivery, cx: &mut gpui_kit::Context<Self>) {
        self.queue.push(delivery);
        if self.flush_scheduled {
            return;
        }
        self.flush_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::ZERO)
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |state, cx| {
                    state.flush_scheduled = false;
                    state.flush(cx);
                });
            }
        })
        .detach();
    }

    fn flush(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let queued = std::mem::take(&mut self.queue);
        let mut changed = false;
        let mut node_runs: HashMap<CanvasId, Vec<app::NodeId>> = HashMap::new();
        for delivery in queued {
            match delivery {
                AppEventDelivery::ResyncRequired => {
                    self.resync(cx);
                    return;
                }
                AppEventDelivery::Event {
                    event: AppEvent::NodeRunChanged { canvas, node, .. },
                    ..
                } => {
                    let nodes = node_runs.entry(canvas).or_default();
                    if !nodes.contains(&node) {
                        nodes.push(node);
                    }
                }
                AppEventDelivery::Event { event, .. } => {
                    changed |= self.apply_event(event, cx);
                }
                _ => {}
            }
        }
        for (canvas, nodes) in node_runs {
            cx.emit(AppStateEvent::NodeRunBatchUpdated { canvas, nodes });
        }
        if changed {
            self.notifications = self.notifications.saturating_add(1);
            cx.notify();
        }
    }

    fn apply_event(&mut self, event: AppEvent, cx: &mut gpui_kit::Context<Self>) -> bool {
        match event {
            AppEvent::ProjectChanged(project) => {
                self.project = project;
                self.semantic_candidates.clear();
                self.refresh_semantic_snapshot();
                cx.emit(AppStateEvent::ProjectChanged);
                true
            }
            AppEvent::ProjectsChanged => {
                self.refresh_projects(cx);
                false
            }
            AppEvent::TaskChanged { task } => {
                if let Some(existing) = self.tasks.iter_mut().find(|item| item.id() == task.id()) {
                    *existing = task;
                } else {
                    self.tasks.push(task);
                }
                prune_finished_tasks(&mut self.tasks);
                cx.emit(AppStateEvent::TasksUpdated);
                true
            }
            AppEvent::ApprovalChanged { id } => {
                self.refresh_approval(id);
                cx.emit(AppStateEvent::PendingInteractionsUpdated);
                true
            }
            AppEvent::QuestionChanged { id } => {
                self.refresh_question(id);
                cx.emit(AppStateEvent::PendingInteractionsUpdated);
                true
            }
            AppEvent::CanvasChanged { canvas, change } => {
                cx.emit(AppStateEvent::CanvasChanged { canvas, change });
                false
            }
            AppEvent::SemanticCanvasChanged { .. } => true,
            AppEvent::CanvasOpened { canvas }
            | AppEvent::CanvasDirty { canvas, .. }
            | AppEvent::SaveSucceeded { canvas }
            | AppEvent::CanvasReloaded { canvas, .. } => {
                let changed = self.refresh_canvas_save(canvas);
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
                changed
            }
            AppEvent::SaveFailed { canvas, error }
            | AppEvent::CanvasCheckFailed { canvas, error } => {
                self.refresh_canvas_save(canvas);
                self.last_error = Some(error);
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
                cx.emit(AppStateEvent::CapabilitiesChanged);
                true
            }
            AppEvent::ExternalChange { path, change } => {
                cx.emit(AppStateEvent::ExternalChange { path, change });
                false
            }
            AppEvent::CapabilityUnavailable(error) => {
                self.last_error = Some(error);
                cx.emit(AppStateEvent::CapabilitiesChanged);
                true
            }
            AppEvent::UpdateChanged { status } => {
                self.update_status = status;
                cx.emit(AppStateEvent::UpdateChanged);
                true
            }
            AppEvent::DocumentSaved { document, .. }
            | AppEvent::DocumentSaveFailed { document, .. } => {
                self.refresh_document_save(document);
                cx.emit(AppStateEvent::DocumentChanged);
                false
            }
            AppEvent::DocumentReloaded { previous, document } => {
                self.document_saves.remove(&previous);
                self.refresh_document_save(document);
                cx.emit(AppStateEvent::DocumentChanged);
                false
            }
            AppEvent::NodeRunChanged { canvas, node, .. } => {
                cx.emit(AppStateEvent::NodeRunBatchUpdated {
                    canvas,
                    nodes: vec![node],
                });
                false
            }
            AppEvent::SemanticSnapshotChanged { snapshot, .. } => {
                self.semantic_snapshot = Some(snapshot);
                true
            }
            AppEvent::SemanticCandidatesChanged {
                node, candidates, ..
            } => {
                self.semantic_candidates.insert(node, candidates);
                cx.emit(AppStateEvent::TasksUpdated);
                false
            }
            AppEvent::SettingsChanged { .. } => {
                cx.emit(AppStateEvent::SettingsChanged);
                false
            }
            AppEvent::RepositoryChanged { .. } => {
                cx.emit(AppStateEvent::RepositoryChanged);
                false
            }
            AppEvent::ProjectTrashChanged { .. } => {
                cx.emit(AppStateEvent::TrashChanged);
                false
            }
            _ => false,
        }
    }

    fn refresh_canvas_save(&mut self, canvas: CanvasId) -> bool {
        match self.handle.canvas_save_state(&canvas) {
            Ok(save) => {
                self.canvas_saves.insert(canvas, save);
                true
            }
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "canvas save state unavailable"
                );
                false
            }
        }
    }

    fn refresh_document_save(&mut self, document: app::DocumentId) {
        match self.handle.document_save_state(&document) {
            Ok(save) => {
                self.document_saves.insert(document, save);
            }
            Err(error) => {
                self.document_saves.remove(&document);
                logging::debug!(
                    error.code = %error.code(),
                    "document save state unavailable"
                );
            }
        }
    }

    pub fn notification_count(&self) -> u64 {
        self.notifications
    }

    pub fn handle(&self) -> &AppHandle {
        &self.handle
    }

    pub fn snapshot(&self) -> &AppSnapshot {
        &self.snapshot
    }

    pub fn semantic_snapshot(&self) -> Option<&Arc<SemanticSnapshot>> {
        self.semantic_snapshot.as_ref()
    }

    pub fn semantic_snapshot_version(&self) -> Option<u64> {
        self.semantic_snapshot
            .as_ref()
            .map(|snapshot| snapshot.version())
    }

    pub fn local_project_state(&self) -> Option<app::ProjectLocalState> {
        match self.handle.local_project_state() {
            Ok(state) => Some(state),
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "local project state unavailable"
                );
                None
            }
        }
    }

    fn refresh_semantic_snapshot(&mut self) {
        self.semantic_snapshot = self.handle.semantic_snapshot().ok();
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn projects(&self) -> &[ProjectSummary] {
        &self.projects
    }

    pub fn tasks(&self) -> &[TaskSnapshot] {
        &self.tasks
    }

    pub fn semantic_candidates(&self, node: &app::SymbolId) -> Option<&[app::CandidateTake]> {
        self.semantic_candidates.get(node).map(Vec::as_slice)
    }

    pub fn approvals(&self) -> &[PendingApproval] {
        &self.approvals
    }

    pub fn questions(&self) -> &[PendingQuestion] {
        &self.questions
    }

    pub fn canvas_save_state(&self, canvas: &CanvasId) -> Option<&CanvasSaveState> {
        self.canvas_saves.get(canvas)
    }

    pub fn document_save_state(
        &self,
        document: &app::DocumentId,
    ) -> Option<&app::DocumentSaveState> {
        self.document_saves.get(document)
    }

    pub fn canvas_save_failure(&self) -> bool {
        self.canvas_saves
            .values()
            .any(|state| state.save_error().is_some())
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.canvas_saves
            .values()
            .any(|canvas| canvas.is_modified() || canvas.save_error().is_some())
            || self
                .document_saves
                .values()
                .any(|document| document.save_error().is_some())
    }

    pub fn local_model_status(&self) -> &LocalModelSummary {
        &self.local_model
    }

    pub fn is_asr_ready(&self) -> bool {
        self.asr_ready
    }

    pub fn resync_count(&self) -> u64 {
        self.resync_count
    }

    pub fn update_status(&self) -> &UpdateStatus {
        &self.update_status
    }

    pub fn take_error(&mut self) -> Option<AppError> {
        self.last_error.take()
    }

    pub fn resync(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.generation = self.generation.saturating_add(1);
        self.resync_count = self.resync_count.saturating_add(1);
        let (snapshot, events) = self.handle.subscribe();
        self.snapshot = snapshot;
        self.project = self.snapshot.project().cloned();
        self.tasks = self.snapshot.tasks().to_vec();
        prune_finished_tasks(&mut self.tasks);
        self.approvals = self.snapshot.pending_approvals().to_vec();
        self.questions = self.snapshot.pending_questions().to_vec();
        self.canvas_saves = self
            .snapshot
            .canvases()
            .iter()
            .map(|save| (*save.canvas(), save.clone()))
            .collect();
        self.document_saves = self
            .snapshot
            .documents()
            .iter()
            .map(|save| (*save.document(), save.clone()))
            .collect();
        self.refresh_semantic_snapshot();
        self.queue.clear();
        self.start_pump(events, cx);
        self.refresh_projects(cx);
        cx.emit(AppStateEvent::SnapshotReplaced);
        cx.notify();
    }

    pub fn refresh_projects(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let handle = self.handle.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(projects) = handle.list_projects().await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |state, cx| {
                    state.projects = projects;
                    cx.emit(AppStateEvent::ProjectsListChanged);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_approval(&mut self, id: ApprovalId) {
        match self.handle.pending_approval(&id) {
            Some(approval) => {
                if let Some(existing) = self.approvals.iter_mut().find(|item| item.id() == &id) {
                    *existing = approval;
                } else {
                    self.approvals.push(approval);
                }
            }
            None => self.approvals.retain(|item| item.id() != &id),
        }
    }

    fn refresh_question(&mut self, id: app::QuestionId) {
        match self.handle.pending_question(&id) {
            Some(question) => {
                if let Some(existing) = self.questions.iter_mut().find(|item| item.id() == &id) {
                    *existing = question;
                } else {
                    self.questions.push(question);
                }
            }
            None => self.questions.retain(|item| item.id() != &id),
        }
    }
}

const FINISHED_TASKS_KEPT: usize = 20;

fn prune_finished_tasks(tasks: &mut Vec<TaskSnapshot>) {
    prune_oldest_finished(tasks, |task| is_finished(task.state()), FINISHED_TASKS_KEPT);
}

fn prune_oldest_finished<T>(items: &mut Vec<T>, finished: impl Fn(&T) -> bool, keep: usize) {
    let finished_count = items.iter().filter(|item| finished(item)).count();
    let mut to_drop = finished_count.saturating_sub(keep);
    items.retain(|item| {
        if to_drop > 0 && finished(item) {
            to_drop -= 1;
            return false;
        }
        true
    });
}

fn is_finished(state: &app::TaskState) -> bool {
    match state {
        app::TaskState::Succeeded
        | app::TaskState::Cancelled
        | app::TaskState::Interrupted
        | app::TaskState::Failed(_) => true,
        app::TaskState::Queued | app::TaskState::Running | app::TaskState::ResultUnknown(_) => {
            false
        }
        _ => false,
    }
}

impl gpui_kit::EventEmitter<AppStateEvent> for AppState {}

#[cfg(test)]
mod tests {
    use super::{is_finished, prune_oldest_finished};
    use app::{AppError, ErrorCode, TaskState};

    fn test_error() -> AppError {
        AppError::new(ErrorCode::from_static("ui.task_pruning"))
    }

    #[test]
    fn pruning_drops_only_the_oldest_finished_items() {
        let mut items = vec![1, 2, 3, 4, 5, 6];
        prune_oldest_finished(&mut items, |item| item % 2 == 0, 1);
        assert_eq!(items, vec![1, 3, 5, 6]);
    }

    #[test]
    fn pruning_never_evicts_running_items() {
        let mut items = vec![
            (1, false),
            (2, true),
            (3, true),
            (4, false),
            (5, true),
            (6, true),
        ];
        prune_oldest_finished(&mut items, |(_, finished)| *finished, 1);
        assert_eq!(items, vec![(1, false), (4, false), (6, true)]);
    }

    #[test]
    fn finished_pruning_skips_running_and_result_unknown_tasks() {
        assert!(!is_finished(&TaskState::Queued));
        assert!(!is_finished(&TaskState::Running));
        assert!(is_finished(&TaskState::Succeeded));
        assert!(is_finished(&TaskState::Failed(test_error())));
        assert!(is_finished(&TaskState::Cancelled));
        assert!(is_finished(&TaskState::Interrupted));
        assert!(!is_finished(&TaskState::ResultUnknown(test_error())));
    }
}
