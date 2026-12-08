use std::collections::HashMap;

use app::{
    AppEvent, AppEventDelivery, AppHandle, AppSnapshot, ApprovalId, CanvasChange, CanvasId,
    ExternalFileChange, PendingApproval, PendingQuestion, ProjectSummary, TaskSnapshot,
    WorkspacePath,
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
}

pub struct AppState {
    handle: AppHandle,
    snapshot: AppSnapshot,
    project: Option<ProjectSummary>,
    projects: Vec<ProjectSummary>,
    tasks: Vec<TaskSnapshot>,
    approvals: Vec<PendingApproval>,
    questions: Vec<PendingQuestion>,
    local_model: LocalModelSummary,
    asr_ready: bool,
    resync_count: u64,
    pending_node_runs: HashMap<CanvasId, Vec<app::NodeId>>,
}

impl AppState {
    pub fn new(handle: AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self {
        let (snapshot, mut events) = handle.subscribe();
        let project = snapshot.project().cloned();
        let tasks = snapshot.tasks().to_vec();
        let approvals = snapshot.pending_approvals().to_vec();
        let questions = snapshot.pending_questions().to_vec();
        let loader = handle.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(projects) = loader.list_projects().await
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
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            while let Some(delivery) = events.next().await {
                let Some(this) = weak.upgrade() else {
                    break;
                };
                this.update(cx, |state, cx| state.apply_delivery(delivery, cx));
            }
        })
        .detach();
        Self {
            handle,
            snapshot,
            project,
            projects: Vec::new(),
            tasks,
            approvals,
            questions,
            local_model: LocalModelSummary::Disabled,
            asr_ready: false,
            resync_count: 0,
            pending_node_runs: HashMap::new(),
        }
    }

    pub fn handle(&self) -> &AppHandle {
        &self.handle
    }

    pub fn snapshot(&self) -> &AppSnapshot {
        &self.snapshot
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

    pub fn approvals(&self) -> &[PendingApproval] {
        &self.approvals
    }

    pub fn questions(&self) -> &[PendingQuestion] {
        &self.questions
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

    pub fn resync(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let (snapshot, mut events) = self.handle.subscribe();
        self.snapshot = snapshot;
        self.project = self.snapshot.project().cloned();
        self.tasks = self.snapshot.tasks().to_vec();
        self.approvals = self.snapshot.pending_approvals().to_vec();
        self.questions = self.snapshot.pending_questions().to_vec();
        self.resync_count = self.resync_count.saturating_add(1);
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            while let Some(delivery) = events.next().await {
                let Some(this) = weak.upgrade() else {
                    break;
                };
                this.update(cx, |state, cx| state.apply_delivery(delivery, cx));
            }
        })
        .detach();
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

    fn apply_delivery(&mut self, delivery: AppEventDelivery, cx: &mut gpui_kit::Context<Self>) {
        match delivery {
            AppEventDelivery::Event { event, .. } => self.apply_event(event, cx),
            _ => {
                self.resync_count = self.resync_count.saturating_add(1);
                self.refresh_projects(cx);
                cx.emit(AppStateEvent::SnapshotReplaced);
                cx.notify();
            }
        }
    }

    fn apply_event(&mut self, event: AppEvent, cx: &mut gpui_kit::Context<Self>) {
        match event {
            AppEvent::ProjectChanged(project) => {
                self.project = project;
                cx.emit(AppStateEvent::ProjectChanged);
                cx.notify();
            }
            AppEvent::ProjectsChanged => {
                self.refresh_projects(cx);
            }
            AppEvent::TaskChanged { task } => {
                if let Some(existing) = self.tasks.iter_mut().find(|item| item.id() == task.id()) {
                    *existing = task;
                } else {
                    self.tasks.push(task);
                }
                cx.emit(AppStateEvent::TasksUpdated);
                cx.notify();
            }
            AppEvent::ApprovalChanged { id } => {
                self.refresh_approval(id, cx);
            }
            AppEvent::QuestionChanged { id } => {
                self.refresh_question(id, cx);
            }
            AppEvent::CanvasChanged { canvas, change } => {
                let entry = self.pending_node_runs.entry(canvas).or_default();
                entry.extend(
                    change
                        .added()
                        .iter()
                        .chain(change.changed().iter())
                        .cloned(),
                );
                cx.emit(AppStateEvent::CanvasChanged { canvas, change });
            }
            AppEvent::CanvasDirty { canvas, .. } | AppEvent::SaveSucceeded { canvas } => {
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
            }
            AppEvent::SaveFailed { canvas, error } => {
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
                self.handle_capability(error, cx);
            }
            AppEvent::ExternalChange { path, change } => {
                cx.emit(AppStateEvent::ExternalChange { path, change });
            }
            AppEvent::CapabilityUnavailable(error) => {
                self.handle_capability(error, cx);
            }
            AppEvent::SettingsChanged { .. } => {
                cx.emit(AppStateEvent::SettingsChanged);
                cx.notify();
            }
            AppEvent::NodeRunChanged { canvas, node, .. } => {
                self.pending_node_runs
                    .entry(canvas)
                    .or_default()
                    .push(node.clone());
                cx.emit(AppStateEvent::NodeRunBatchUpdated {
                    canvas,
                    nodes: vec![node],
                });
            }
            AppEvent::DocumentSaved { .. }
            | AppEvent::DocumentSaveFailed { .. }
            | AppEvent::DocumentReloaded { .. } => {
                cx.emit(AppStateEvent::DocumentChanged);
            }
            AppEvent::CanvasOpened { canvas } => {
                self.pending_node_runs.entry(canvas).or_default();
            }
            AppEvent::CanvasReloaded { canvas, .. } => {
                self.pending_node_runs.entry(canvas).or_default();
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
            }
            AppEvent::CanvasCheckFailed { canvas, error } => {
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
                self.handle_capability(error, cx);
            }
            _ => {}
        }
    }

    fn refresh_approval(&mut self, id: ApprovalId, cx: &mut gpui_kit::Context<Self>) {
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
        cx.emit(AppStateEvent::PendingInteractionsUpdated);
        cx.notify();
    }

    fn refresh_question(&mut self, id: app::QuestionId, cx: &mut gpui_kit::Context<Self>) {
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
        cx.emit(AppStateEvent::PendingInteractionsUpdated);
        cx.notify();
    }

    fn handle_capability(&mut self, error: app::AppError, cx: &mut gpui_kit::Context<Self>) {
        logging::warn!(
            error.code = %error.code(),
            error.id = %error.id(),
            "ui capability unavailable"
        );
        cx.emit(AppStateEvent::CapabilitiesChanged);
        cx.notify();
    }
}

impl gpui_kit::EventEmitter<AppStateEvent> for AppState {}
