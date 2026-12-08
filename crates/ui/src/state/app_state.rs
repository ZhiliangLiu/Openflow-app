use std::collections::HashMap;

use app::{
    AppError, AppEvent, AppEventDelivery, AppHandle, AppSnapshot, ApprovalId, CanvasChange,
    CanvasId, CanvasSaveState, ExternalFileChange, PendingApproval, PendingQuestion,
    ProjectSummary, TaskSnapshot, UpdateStatus, WorkspacePath,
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
    local_model: LocalModelSummary,
    asr_ready: bool,
    resync_count: u64,
    update_status: UpdateStatus,
    queue: Vec<AppEventDelivery>,
    flush_scheduled: bool,
    generation: u64,
    last_error: Option<AppError>,
}

impl AppState {
    pub fn new(handle: AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self {
        let (snapshot, events) = handle.subscribe();
        let mut state = Self {
            handle: handle.clone(),
            project: snapshot.project().cloned(),
            projects: Vec::new(),
            tasks: snapshot.tasks().to_vec(),
            approvals: snapshot.pending_approvals().to_vec(),
            questions: snapshot.pending_questions().to_vec(),
            canvas_saves: snapshot
                .canvases()
                .iter()
                .map(|save| (*save.canvas(), save.clone()))
                .collect(),
            local_model: LocalModelSummary::Disabled,
            asr_ready: false,
            resync_count: 0,
            update_status: handle.update_status(),
            snapshot,
            queue: Vec::new(),
            flush_scheduled: false,
            generation: 0,
            last_error: None,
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
                .timer(std::time::Duration::from_millis(0))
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
                AppEventDelivery::Event { event, .. } => self.apply_event(event, cx),
                _ => {}
            }
        }
        for (canvas, nodes) in node_runs {
            cx.emit(AppStateEvent::NodeRunBatchUpdated { canvas, nodes });
        }
        cx.notify();
    }

    fn apply_event(&mut self, event: AppEvent, cx: &mut gpui_kit::Context<Self>) {
        match event {
            AppEvent::ProjectChanged(project) => {
                self.project = project;
                cx.emit(AppStateEvent::ProjectChanged);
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
            }
            AppEvent::ApprovalChanged { id } => {
                self.refresh_approval(id);
                cx.emit(AppStateEvent::PendingInteractionsUpdated);
            }
            AppEvent::QuestionChanged { id } => {
                self.refresh_question(id);
                cx.emit(AppStateEvent::PendingInteractionsUpdated);
            }
            AppEvent::CanvasChanged { canvas, change } => {
                cx.emit(AppStateEvent::CanvasChanged { canvas, change });
            }
            AppEvent::CanvasOpened { canvas } => {
                if let Ok(save) = self.handle.canvas_save_state(&canvas) {
                    self.canvas_saves.insert(canvas, save);
                }
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
            }
            AppEvent::CanvasDirty { canvas, .. } | AppEvent::SaveSucceeded { canvas } => {
                if let Ok(save) = self.handle.canvas_save_state(&canvas) {
                    self.canvas_saves.insert(canvas, save);
                }
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
            }
            AppEvent::SaveFailed { canvas, error }
            | AppEvent::CanvasCheckFailed { canvas, error } => {
                if let Ok(save) = self.handle.canvas_save_state(&canvas) {
                    self.canvas_saves.insert(canvas, save);
                }
                self.last_error = Some(error);
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
                cx.emit(AppStateEvent::CapabilitiesChanged);
            }
            AppEvent::CanvasReloaded { canvas, .. } => {
                if let Ok(save) = self.handle.canvas_save_state(&canvas) {
                    self.canvas_saves.insert(canvas, save);
                }
                cx.emit(AppStateEvent::CanvasSaveStateChanged { canvas });
            }
            AppEvent::ExternalChange { path, change } => {
                cx.emit(AppStateEvent::ExternalChange { path, change });
            }
            AppEvent::CapabilityUnavailable(error) => {
                self.last_error = Some(error);
                cx.emit(AppStateEvent::CapabilitiesChanged);
            }
            AppEvent::UpdateChanged { status } => {
                self.update_status = status;
                cx.emit(AppStateEvent::UpdateChanged);
            }
            AppEvent::DocumentSaved { .. }
            | AppEvent::DocumentSaveFailed { .. }
            | AppEvent::DocumentReloaded { .. } => {
                cx.emit(AppStateEvent::DocumentChanged);
            }
            AppEvent::NodeRunChanged { canvas, node, .. } => {
                cx.emit(AppStateEvent::NodeRunBatchUpdated {
                    canvas,
                    nodes: vec![node],
                });
            }
            AppEvent::SettingsChanged { .. } => {
                cx.emit(AppStateEvent::SettingsChanged);
            }
            _ => {}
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

    pub fn canvas_save_state(&self, canvas: &CanvasId) -> Option<&CanvasSaveState> {
        self.canvas_saves.get(canvas)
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
        self.approvals = self.snapshot.pending_approvals().to_vec();
        self.questions = self.snapshot.pending_questions().to_vec();
        self.canvas_saves = self
            .snapshot
            .canvases()
            .iter()
            .map(|save| (*save.canvas(), save.clone()))
            .collect();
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

impl gpui_kit::EventEmitter<AppStateEvent> for AppState {}
