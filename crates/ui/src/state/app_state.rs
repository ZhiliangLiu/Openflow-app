use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use app::{
    AppError, AppEvent, AppEventDelivery, AppHandle, AppSnapshot, ApprovalId, ExternalFileChange,
    PendingApproval, PendingQuestion, ProjectSummary, SemanticSnapshot, TaskSnapshot, UpdateStatus,
    WorkspacePath,
};
use gpui_kit::{AppContext as _, SharedString};
use theme::MotionTokens;

use crate::design::media::viewer::MediaViewer;

#[derive(Clone, Debug)]
pub enum PluginAvailability {
    Loading,
    Ready,
    Unavailable(AppError),
    Failed(AppError),
}

#[derive(Clone, Debug)]
pub enum AppStateEvent {
    SnapshotReplaced,
    ProjectChanged,
    SessionOpenRequested,
    ProjectsListChanged,
    DocumentChanged,
    TasksUpdated,
    OpenGenerationNode,
    PendingInteractionsUpdated,
    ExternalChange {
        path: WorkspacePath,
        change: Option<ExternalFileChange>,
    },
    CapabilitiesChanged,
    SettingsChanged,
    UpdateChanged,
    RepositoryChanged,
    TrashChanged,
    PluginsChanged,
    PluginSettingsChanged {
        plugin: app::PluginId,
    },
    PluginActivityChanged {
        plugin: app::PluginId,
        reload_settings: bool,
    },
    PluginNodeStatusChanged {
        canvas: WorkspacePath,
    },
}

#[derive(Clone, Debug)]
struct ContributionConfirmRequest {
    request_id: String,
    plugin_name: String,
    kinds: Vec<app::AssistantContribution>,
}

#[derive(Default)]
struct ContributionConfirmQueue {
    pending: VecDeque<ContributionConfirmRequest>,
    active: Option<String>,
    waiting_for_modal: bool,
}

impl ContributionConfirmQueue {
    fn enqueue(&mut self, request: ContributionConfirmRequest) {
        self.pending.push_back(request);
    }

    fn take_next(&mut self) -> Option<ContributionConfirmRequest> {
        if self.active.is_some() {
            return None;
        }
        let request = self.pending.pop_front()?;
        self.active = Some(request.request_id.clone());
        Some(request)
    }

    fn requeue(&mut self, request: ContributionConfirmRequest) {
        self.active = None;
        self.pending.push_front(request);
    }

    fn finish(&mut self, request_id: &str) -> bool {
        if self.active.as_deref() != Some(request_id) {
            return false;
        }
        self.active = None;
        true
    }
}

fn deny_contribution_confirmation(handle: &AppHandle, request_id: &str) {
    if let Err(error) = handle.answer_plugin_contribution_confirm(request_id, false) {
        logging::debug!(
            error.code = %error.code(),
            "plugin contribution confirmation expired"
        );
    }
}

#[derive(Clone, Debug)]
struct PolicyConfirmRequest {
    confirmation_id: String,
    plugin_name: String,
    changes: Vec<app::PluginPolicyConfirmChange>,
}

#[derive(Default)]
struct PolicyConfirmQueue {
    pending: VecDeque<PolicyConfirmRequest>,
    waiting_for_modal: bool,
}

impl PolicyConfirmQueue {
    fn enqueue(&mut self, request: PolicyConfirmRequest) {
        self.pending.push_back(request);
    }

    fn take_next(&mut self) -> Option<PolicyConfirmRequest> {
        self.pending.pop_front()
    }

    fn requeue(&mut self, request: PolicyConfirmRequest) {
        self.pending.push_front(request);
    }
}

fn deny_policy_confirmation(handle: &AppHandle, confirmation_id: &str) {
    if let Err(error) = handle.answer_plugin_policy_confirmation(confirmation_id, false) {
        logging::debug!(
            error.code = %error.code(),
            "plugin policy confirmation expired"
        );
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PendingGenerationNode {
    directory: Option<PathBuf>,
    node: app::NodeId,
}

impl PendingGenerationNode {
    pub(crate) fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    pub(crate) fn node(&self) -> &app::NodeId {
        &self.node
    }
}

pub struct AppState {
    handle: AppHandle,
    snapshot: AppSnapshot,
    project: Option<ProjectSummary>,
    projects: Vec<ProjectSummary>,
    tasks: Vec<TaskSnapshot>,
    pending_generation_node: Option<PendingGenerationNode>,
    approvals: Vec<PendingApproval>,
    questions: Vec<PendingQuestion>,
    document_saves: HashMap<app::DocumentId, app::DocumentSaveState>,
    semantic_snapshot: Option<Arc<SemanticSnapshot>>,
    semantic_candidates: HashMap<app::NodeKey, Vec<app::CandidateTake>>,
    active_generation_tasks: HashMap<app::SymbolId, app::TaskId>,
    starting_generation_nodes: HashSet<app::SymbolId>,
    queued_generations: HashMap<app::SymbolId, u8>,
    active_canvas: Option<WorkspacePath>,
    pending_agent_session: Option<app::SessionFile>,
    prompt_drafts: BTreeMap<app::SymbolId, String>,
    resync_count: u64,
    update_status: UpdateStatus,
    queue: Vec<AppEventDelivery>,
    flush_scheduled: bool,
    generation: u64,
    last_error: Option<AppError>,
    notifications: u64,
    projects_generation: u64,
    plugin_availability: PluginAvailability,
    installed_plugins: Vec<app::InstalledPlugin>,
    plugin_statuses: Vec<app::PluginNodeStatus>,
    plugin_captures: Vec<app::PluginCaptureConfirmation>,
    plugin_locale: String,
    contribution_confirms: ContributionConfirmQueue,
    policy_confirms: PolicyConfirmQueue,
    can_undo: bool,
    can_redo: bool,
}

impl AppState {
    pub fn new(handle: AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self {
        let (snapshot, events) = handle.subscribe();
        let can_undo = snapshot.can_undo();
        let can_redo = snapshot.can_redo();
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
            pending_generation_node: None,
            approvals: snapshot.pending_approvals().to_vec(),
            questions: snapshot.pending_questions().to_vec(),
            document_saves: snapshot
                .documents()
                .iter()
                .map(|save| (*save.document(), save.clone()))
                .collect(),
            semantic_snapshot: handle.semantic_snapshot().ok(),
            semantic_candidates: HashMap::new(),
            active_generation_tasks: HashMap::new(),
            starting_generation_nodes: HashSet::new(),
            queued_generations: HashMap::new(),
            active_canvas: local_state_canvas(&handle),
            pending_agent_session: None,
            prompt_drafts: BTreeMap::new(),
            resync_count: 0,
            update_status: handle.update_status(),
            snapshot,
            queue: Vec::new(),
            flush_scheduled: false,
            generation: 0,
            last_error: None,
            notifications: 0,
            projects_generation: 0,
            plugin_availability: PluginAvailability::Loading,
            installed_plugins: Vec::new(),
            plugin_statuses: Vec::new(),
            plugin_captures: Vec::new(),
            plugin_locale: String::new(),
            contribution_confirms: ContributionConfirmQueue::default(),
            policy_confirms: PolicyConfirmQueue::default(),
            can_undo,
            can_redo,
        };
        state.start_pump(events, cx);
        state.refresh_projects(cx);
        state.refresh_plugins(cx);
        state
    }

    pub fn can_undo(&self) -> bool {
        self.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo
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
        for delivery in queued {
            match delivery {
                AppEventDelivery::ResyncRequired => {
                    self.resync(cx);
                    return;
                }
                AppEventDelivery::Event { event, .. } => {
                    changed |= self.apply_event(event, cx);
                }
                _ => {}
            }
        }
        if changed {
            self.notifications = self.notifications.saturating_add(1);
            cx.notify();
        }
    }

    fn apply_event(&mut self, event: AppEvent, cx: &mut gpui_kit::Context<Self>) -> bool {
        match event {
            AppEvent::ProjectChanged(project) => {
                let same_project = match (&self.project, &project) {
                    (Some(current), Some(next)) => {
                        current.directory() == next.directory()
                            && current.project_id() == next.project_id()
                    }
                    (None, None) => true,
                    _ => false,
                };
                if !same_project {
                    self.can_undo = false;
                    self.can_redo = false;
                    self.document_saves.clear();
                    self.prompt_drafts.clear();
                    self.semantic_candidates.clear();
                    reset_project_generation_state(
                        &mut self.active_generation_tasks,
                        &mut self.starting_generation_nodes,
                        &mut self.queued_generations,
                    );
                }
                self.project = project;
                self.refresh_active_canvas();
                self.refresh_semantic_snapshot();
                self.sync_plugin_canvas_state();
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
                self.prune_generation_tasks(false);
                prune_finished_tasks(&mut self.tasks);
                cx.emit(AppStateEvent::TasksUpdated);
                true
            }
            AppEvent::TaskRemoved { task } => {
                self.tasks.retain(|item| item.id() != &task);
                self.prune_generation_tasks(false);
                cx.emit(AppStateEvent::TasksUpdated);
                true
            }
            AppEvent::TasksCleared => {
                self.tasks.retain(|task| !is_finished(task.state()));
                self.prune_generation_tasks(false);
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
            AppEvent::SemanticCanvasChanged { path, .. } => {
                self.active_canvas = Some(path);
                self.sync_plugin_canvas_state();
                true
            }
            AppEvent::ExternalChange { path, change } => {
                cx.emit(AppStateEvent::ExternalChange { path, change });
                false
            }
            AppEvent::CapabilityUnavailable(error) => {
                if self.handle.plugin_capability_error().is_some() {
                    self.plugin_availability = PluginAvailability::Unavailable(error.clone());
                }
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
            AppEvent::SemanticSnapshotChanged {
                snapshot, paths, ..
            } => {
                self.semantic_snapshot = Some(snapshot);
                let open_documents = self.handle.open_document_paths();
                for path in paths {
                    if open_documents.contains(&path) {
                        continue;
                    }
                    if is_template_path(&path) || path.as_str().starts_with("media/") {
                        cx.emit(AppStateEvent::ExternalChange { path, change: None });
                    }
                }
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
                if rust_i18n::locale().to_string() != self.plugin_locale {
                    self.refresh_plugin_labels(cx);
                }
                false
            }
            AppEvent::PluginsChanged { .. } => {
                self.refresh_plugins(cx);
                true
            }
            AppEvent::PluginSettingsChanged { plugin, .. } => {
                cx.emit(AppStateEvent::PluginSettingsChanged { plugin });
                false
            }
            AppEvent::PluginAssistantChanged { plugin } => {
                cx.emit(AppStateEvent::PluginSettingsChanged {
                    plugin: plugin.clone(),
                });
                cx.emit(AppStateEvent::PluginActivityChanged {
                    plugin,
                    reload_settings: false,
                });
                false
            }
            AppEvent::PluginActivityChanged { plugin } => {
                cx.emit(AppStateEvent::PluginActivityChanged {
                    plugin,
                    reload_settings: true,
                });
                false
            }
            AppEvent::PluginContributionConfirmRequested {
                request_id,
                plugin_name,
                kinds,
                ..
            } => {
                self.contribution_confirms
                    .enqueue(ContributionConfirmRequest {
                        request_id,
                        plugin_name,
                        kinds,
                    });
                self.schedule_contribution_confirmation(cx);
                false
            }
            AppEvent::PluginPolicyConfirmRequested {
                confirmation_id,
                plugin_name,
                changes,
                ..
            } => {
                self.policy_confirms.enqueue(PolicyConfirmRequest {
                    confirmation_id,
                    plugin_name,
                    changes,
                });
                self.schedule_policy_confirmation(cx);
                false
            }
            AppEvent::PluginNodeStatusChanged { canvas, .. } => {
                if self.active_canvas().as_ref() == Some(&canvas) {
                    self.refresh_plugin_statuses(cx);
                }
                cx.emit(AppStateEvent::PluginNodeStatusChanged { canvas });
                true
            }
            AppEvent::PluginCaptureConfirmationChanged { .. } => {
                self.refresh_plugin_captures(cx);
                cx.emit(AppStateEvent::PluginsChanged);
                true
            }
            AppEvent::RepositoryChanged { .. } => {
                cx.emit(AppStateEvent::RepositoryChanged);
                false
            }
            AppEvent::ProjectHistoryChanged {
                can_undo, can_redo, ..
            } => {
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                true
            }
            AppEvent::ProjectTrashChanged { .. } => {
                cx.emit(AppStateEvent::TrashChanged);
                false
            }
            _ => false,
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

    pub fn active_canvas(&self) -> Option<WorkspacePath> {
        self.active_canvas
            .clone()
            .or_else(|| local_state_canvas(&self.handle))
    }

    pub fn set_active_canvas(
        &mut self,
        canvas: Option<WorkspacePath>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let changed = self.active_canvas != canvas;
        self.active_canvas = canvas;
        self.sync_plugin_canvas_state();
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn active_canvas_scope(&self) -> app::SymbolScope {
        self.active_canvas()
            .and_then(|path| canvas_scope_for_path(&path))
            .unwrap_or(app::SymbolScope::Global)
    }

    pub fn open_agent_session(&mut self, file: app::SessionFile, cx: &mut gpui_kit::Context<Self>) {
        self.pending_agent_session = Some(file);
        cx.emit(AppStateEvent::SessionOpenRequested);
    }

    pub fn take_pending_agent_session(&mut self) -> Option<app::SessionFile> {
        self.pending_agent_session.take()
    }

    pub fn request_generation_node(
        &mut self,
        directory: Option<PathBuf>,
        node: app::NodeId,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.pending_generation_node = Some(PendingGenerationNode { directory, node });
        cx.emit(AppStateEvent::OpenGenerationNode);
    }

    pub(crate) fn pending_generation_node(&self) -> Option<&PendingGenerationNode> {
        self.pending_generation_node.as_ref()
    }

    pub(crate) fn take_pending_generation_node_for_project(
        &mut self,
        directory: Option<&Path>,
    ) -> Option<PendingGenerationNode> {
        let matches = self
            .pending_generation_node
            .as_ref()
            .is_some_and(|pending| match (pending.directory(), directory) {
                (Some(target), Some(current)) => target == current,
                (Some(_), None) => false,
                (None, _) => true,
            });
        if !matches {
            return None;
        }
        self.pending_generation_node.take()
    }

    pub fn set_prompt_draft(
        &mut self,
        node: app::SymbolId,
        prompt: String,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.prompt_drafts.get(&node).map(String::as_str) == Some(prompt.as_str()) {
            return;
        }
        self.prompt_drafts.insert(node, prompt);
        cx.notify();
    }

    pub fn prompt_draft(&self, node: &app::SymbolId) -> Option<&str> {
        self.prompt_drafts.get(node).map(String::as_str)
    }

    pub fn clear_prompt_draft(&mut self, node: &app::SymbolId, cx: &mut gpui_kit::Context<Self>) {
        if self.prompt_drafts.remove(node).is_some() {
            cx.notify();
        }
    }

    pub fn clear_prompt_drafts(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if !self.prompt_drafts.is_empty() {
            self.prompt_drafts.clear();
            cx.notify();
        }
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

    fn refresh_active_canvas(&mut self) {
        self.active_canvas = local_state_canvas(&self.handle);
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

    pub fn semantic_candidates(&self, node: &app::NodeKey) -> Option<&[app::CandidateTake]> {
        self.semantic_candidates.get(node).map(Vec::as_slice)
    }

    pub(crate) fn node_key(&self, symbol: &app::SymbolId) -> app::NodeKey {
        let active_scope = self.active_canvas.as_ref().and_then(canvas_scope_for_path);
        if let Some(snapshot) = &self.semantic_snapshot {
            let mut matching = snapshot
                .symbols()
                .filter(|row| row.root() == symbol)
                .map(|row| row.scope().clone())
                .collect::<Vec<_>>();
            matching.sort_by(|left, right| left.to_string().cmp(&right.to_string()));
            matching.dedup();
            if let Some(scope) = active_scope.as_ref()
                && matching.contains(scope)
            {
                return app::NodeKey::new(scope.clone(), symbol.clone());
            }
            if let Some(scope) = matching
                .iter()
                .find(|scope| matches!(**scope, app::SymbolScope::Canvas(_)))
                .or_else(|| matching.first())
            {
                return app::NodeKey::new(scope.clone(), symbol.clone());
            }
        }
        if let Some(scope) = active_scope {
            return app::NodeKey::new(scope, symbol.clone());
        }
        app::NodeKey::global(symbol.clone())
    }

    pub fn begin_generation_start(
        &mut self,
        node: app::SymbolId,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.starting_generation_nodes.insert(node) {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
    }

    pub fn end_generation_start(&mut self, node: &app::SymbolId, cx: &mut gpui_kit::Context<Self>) {
        if self.starting_generation_nodes.remove(node) {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
    }

    pub fn register_generation_task(
        &mut self,
        node: app::SymbolId,
        task_id: app::TaskId,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if let Some(snapshot) = self.handle.task(&task_id) {
            if let Some(existing) = self.tasks.iter_mut().find(|item| item.id() == &task_id) {
                *existing = snapshot;
            } else {
                self.tasks.push(snapshot);
                prune_finished_tasks(&mut self.tasks);
            }
        }
        let ended_start = self.starting_generation_nodes.remove(&node);
        let already_finished = self
            .tasks
            .iter()
            .find(|snapshot| snapshot.id() == &task_id)
            .is_some_and(|snapshot| !is_generating_state(snapshot.state()));
        let tracked = if already_finished {
            self.active_generation_tasks.remove(&node).is_some()
        } else {
            track_generation_task(&mut self.active_generation_tasks, node, task_id)
        };
        if ended_start || tracked {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
    }

    pub fn clear_generation_task(
        &mut self,
        node: &app::SymbolId,
        task_id: &app::TaskId,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if untrack_generation_task(&mut self.active_generation_tasks, node, task_id) {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
    }

    pub fn enqueue_generation(
        &mut self,
        node: app::SymbolId,
        cx: &mut gpui_kit::Context<Self>,
    ) -> u8 {
        let (count, changed) = enqueue_queued_generation(&mut self.queued_generations, node);
        if changed {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
        count
    }

    pub fn queued_generation_count(&self, node: &app::SymbolId) -> u8 {
        queued_generation_count(&self.queued_generations, node)
    }

    pub fn queued_generation_nodes(&self) -> Vec<app::SymbolId> {
        self.queued_generations.keys().cloned().collect()
    }

    pub fn take_queued_generation(
        &mut self,
        node: &app::SymbolId,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if take_queued_generation_entry(&mut self.queued_generations, node) {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn clear_queued_generations(
        &mut self,
        node: &app::SymbolId,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if clear_queued_generation_entry(&mut self.queued_generations, node) {
            cx.emit(AppStateEvent::TasksUpdated);
            cx.notify();
        }
    }

    pub fn active_generation_task_id(&self, node: &app::SymbolId) -> Option<&app::TaskId> {
        self.active_generation_tasks.get(node)
    }

    pub fn active_generation_task(&self, node: &app::SymbolId) -> Option<&TaskSnapshot> {
        let task_id = self.active_generation_tasks.get(node)?;
        self.tasks
            .iter()
            .find(|snapshot| snapshot.id() == task_id && is_generating_state(snapshot.state()))
    }

    pub fn node_is_starting_generation(&self, node: &app::SymbolId) -> bool {
        self.starting_generation_nodes.contains(node)
    }

    pub fn any_node_is_starting_generation(&self) -> bool {
        !self.starting_generation_nodes.is_empty()
    }

    pub fn node_is_generating(&self, node: &app::SymbolId) -> bool {
        self.active_generation_tasks.contains_key(node)
            || self.starting_generation_nodes.contains(node)
    }

    fn prune_generation_tasks(&mut self, keep_missing: bool) {
        let missing = self
            .active_generation_tasks
            .values()
            .filter(|task_id| !self.tasks.iter().any(|snapshot| snapshot.id() == *task_id))
            .cloned()
            .collect::<Vec<_>>();
        let mut restored = false;
        for task_id in missing {
            if let Some(snapshot) = self.handle.task(&task_id) {
                self.tasks.push(snapshot);
                restored = true;
            }
        }
        if restored {
            prune_finished_tasks(&mut self.tasks);
        }
        let tasks = &self.tasks;
        prune_active_generation_tasks(&mut self.active_generation_tasks, keep_missing, |task_id| {
            tasks
                .iter()
                .find(|snapshot| snapshot.id() == task_id)
                .map(|snapshot| is_generating_state(snapshot.state()))
        });
    }

    pub fn approvals(&self) -> &[PendingApproval] {
        &self.approvals
    }

    pub fn questions(&self) -> &[PendingQuestion] {
        &self.questions
    }

    pub fn document_save_state(
        &self,
        document: &app::DocumentId,
    ) -> Option<&app::DocumentSaveState> {
        self.document_saves.get(document)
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

    pub fn plugin_availability(&self) -> &PluginAvailability {
        &self.plugin_availability
    }

    pub fn plugins(&self) -> &[app::InstalledPlugin] {
        &self.installed_plugins
    }

    pub fn plugin_display_name(&self, plugin: &app::PluginId) -> String {
        self.installed_plugins
            .iter()
            .find(|installed| installed.plugin() == plugin)
            .map_or_else(
                || plugin.as_str().to_owned(),
                |installed| installed.name().to_owned(),
            )
    }

    pub fn plugin_node_statuses(&self) -> &[app::PluginNodeStatus] {
        &self.plugin_statuses
    }

    pub fn plugin_capture_confirmations(&self) -> &[app::PluginCaptureConfirmation] {
        &self.plugin_captures
    }

    pub fn plugin_node_actions(
        &self,
        node: &app::SymbolId,
    ) -> Result<Vec<app::PluginNodeAction>, AppError> {
        self.handle
            .plugin_node_actions(node, rust_i18n::locale().as_ref())
    }

    pub fn refresh_plugins(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let locale = rust_i18n::locale().to_string();
        let canvas = self.active_canvas();
        match self.handle.plugin_inventory() {
            Ok(inventory) => {
                self.installed_plugins = inventory.plugins().to_vec();
                self.plugin_availability = PluginAvailability::Ready;
                self.plugin_locale = locale.clone();
                self.plugin_statuses = canvas
                    .as_ref()
                    .map(|canvas| self.handle.plugin_node_statuses(canvas, &locale))
                    .unwrap_or_default();
                self.plugin_captures = canvas
                    .as_ref()
                    .map(|canvas| self.handle.pending_plugin_capture_confirmations(canvas))
                    .unwrap_or_default();
            }
            Err(error) => {
                self.installed_plugins.clear();
                self.plugin_statuses.clear();
                self.plugin_captures.clear();
                self.plugin_locale = locale;
                self.plugin_availability = if self.handle.plugin_capability_error().is_some() {
                    PluginAvailability::Unavailable(error)
                } else {
                    PluginAvailability::Failed(error)
                };
            }
        }
        cx.emit(AppStateEvent::PluginsChanged);
        cx.notify();
    }

    fn sync_plugin_canvas_state(&mut self) {
        let Some(canvas) = self.active_canvas() else {
            self.plugin_statuses.clear();
            self.plugin_captures.clear();
            return;
        };
        let locale = rust_i18n::locale().to_string();
        self.plugin_statuses = self.handle.plugin_node_statuses(&canvas, &locale);
        self.plugin_captures = self.handle.pending_plugin_capture_confirmations(&canvas);
    }

    pub fn refresh_plugin_statuses(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.sync_plugin_canvas_state();
        cx.notify();
    }

    pub fn refresh_plugin_captures(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.plugin_captures = self
            .active_canvas()
            .as_ref()
            .map(|canvas| self.handle.pending_plugin_capture_confirmations(canvas))
            .unwrap_or_default();
        cx.notify();
    }

    pub fn refresh_plugin_labels(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if rust_i18n::locale().to_string() != self.plugin_locale {
            self.refresh_plugins(cx);
        }
    }

    fn schedule_contribution_confirmation(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.contribution_confirms.waiting_for_modal {
            return;
        }
        let Some(next) = self.contribution_confirms.take_next() else {
            return;
        };
        let weak = cx.weak_entity();
        let handle = self.handle.clone();
        cx.defer(move |cx| {
            let request_id = next.request_id.clone();
            let Some(window_handle) =
                cx.active_window().or_else(|| cx.windows().first().copied())
            else {
                deny_contribution_confirmation(&handle, &request_id);
                if let Some(state) = weak.upgrade() {
                    state.update(cx, |state, cx| {
                        state.finish_contribution_confirmation(&request_id, cx);
                    });
                }
                return;
            };
            let answer_handle = handle.clone();
            let answer_weak = weak.clone();
            let answer_request_id = request_id.clone();
            let on_answer: Rc<dyn Fn(bool, &mut gpui_kit::Window, &mut gpui_kit::App)> =
                Rc::new(move |approved: bool, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                    if let Err(error) = answer_handle
                        .answer_plugin_contribution_confirm(&answer_request_id, approved)
                    {
                        logging::debug!(
                            error.code = %error.code(),
                            "plugin contribution confirmation expired"
                        );
                    }
                    if let Some(state) = answer_weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.finish_contribution_confirmation(&answer_request_id, cx);
                        });
                    }
                });
            let plugin_name = SharedString::from(next.plugin_name.clone());
            let kinds = next.kinds.clone();
            let blocked = window_handle.update(cx, |_, window, cx| {
                if MediaViewer::modal_active(window, cx) {
                    return true;
                }
                crate::plugin_ui::show_plugin_contribution_confirmation(
                    plugin_name,
                    kinds,
                    on_answer,
                    window,
                    cx,
                );
                false
            });
            match blocked {
                Ok(false) => {}
                Ok(true) => {
                    if let Some(state) = weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.contribution_confirms.requeue(next);
                            state.contribution_confirms.waiting_for_modal = true;
                            let base_delay = MotionTokens::default().fast;
                            cx.spawn(async move |this, cx| {
                                let mut attempt = 0u32;
                                loop {
                                    let delay = dialog_poll_delay(attempt, base_delay);
                                    attempt = attempt.saturating_add(1);
                                    cx.background_executor().timer(delay).await;
                                    let Some(state) = this.upgrade() else {
                                        break;
                                    };
                                    let ready = cx
                                        .update_window(window_handle, |_, window, cx| {
                                            !MediaViewer::modal_active(window, cx)
                                        })
                                        .unwrap_or(true);
                                    if !ready {
                                        continue;
                                    }
                                    state.update(cx, |state, cx| {
                                        state.contribution_confirms.waiting_for_modal = false;
                                        state.schedule_contribution_confirmation(cx);
                                    });
                                    break;
                                }
                            })
                            .detach();
                        });
                    } else {
                        deny_contribution_confirmation(&handle, &request_id);
                    }
                }
                Err(error) => {
                    logging::warn!(reason = ?error, "plugin contribution confirmation window unavailable");
                    deny_contribution_confirmation(&handle, &request_id);
                    if let Some(state) = weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.finish_contribution_confirmation(&request_id, cx);
                        });
                    }
                }
            }
        });
    }

    fn finish_contribution_confirmation(
        &mut self,
        request_id: &str,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.contribution_confirms.finish(request_id) {
            self.schedule_contribution_confirmation(cx);
        }
    }

    fn schedule_policy_confirmation(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.policy_confirms.waiting_for_modal {
            return;
        }
        let Some(next) = self.policy_confirms.take_next() else {
            return;
        };
        self.policy_confirms.waiting_for_modal = true;
        let weak = cx.weak_entity();
        let handle = self.handle.clone();
        cx.defer(move |cx| {
            let confirmation_id = next.confirmation_id.clone();
            let Some(window_handle) =
                cx.active_window().or_else(|| cx.windows().first().copied())
            else {
                deny_policy_confirmation(&handle, &confirmation_id);
                if let Some(state) = weak.upgrade() {
                    state.update(cx, |state, cx| {
                        state.policy_confirms.waiting_for_modal = false;
                        state.schedule_policy_confirmation(cx);
                    });
                }
                return;
            };
            let plugin_name = next.plugin_name.clone();
            let changes = next.changes.clone();
            let show_handle = handle.clone();
            let show_confirmation_id = confirmation_id.clone();
            let shown = window_handle.update(cx, move |_, window, cx| {
                if MediaViewer::modal_active(window, cx) {
                    return false;
                }
                crate::plugin_ui::show_plugin_policy_confirmation(
                    window,
                    cx,
                    show_handle,
                    show_confirmation_id,
                    plugin_name,
                    changes,
                );
                true
            });
            match shown {
                Ok(true) => {
                    if let Some(state) = weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.watch_policy_dialog_close(window_handle, cx);
                        });
                    }
                }
                Ok(false) => {
                    if let Some(state) = weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.policy_confirms.requeue(next);
                            state.watch_policy_dialog_close(window_handle, cx);
                        });
                    } else {
                        deny_policy_confirmation(&handle, &confirmation_id);
                    }
                }
                Err(error) => {
                    logging::warn!(reason = ?error, "plugin policy confirmation window unavailable");
                    deny_policy_confirmation(&handle, &confirmation_id);
                    if let Some(state) = weak.upgrade() {
                        state.update(cx, |state, cx| {
                            state.policy_confirms.waiting_for_modal = false;
                            state.schedule_policy_confirmation(cx);
                        });
                    }
                }
            }
        });
    }

    fn watch_policy_dialog_close(
        &mut self,
        window_handle: gpui_kit::AnyWindowHandle,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let base_delay = MotionTokens::default().fast;
        cx.spawn(async move |this, cx| {
            let mut attempt = 0u32;
            loop {
                let delay = dialog_poll_delay(attempt, base_delay);
                attempt = attempt.saturating_add(1);
                cx.background_executor().timer(delay).await;
                let Some(state) = this.upgrade() else {
                    break;
                };
                let ready = cx
                    .update_window(window_handle, |_, window, cx| !MediaViewer::modal_active(window, cx))
                    .unwrap_or(true);
                if !ready {
                    continue;
                }
                state.update(cx, |state, cx| {
                    state.policy_confirms.waiting_for_modal = false;
                    state.schedule_policy_confirmation(cx);
                });
                break;
            }
        })
        .detach();
    }

    pub fn resync(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.generation = self.generation.saturating_add(1);
        self.resync_count = self.resync_count.saturating_add(1);
        let (snapshot, events) = self.handle.subscribe();
        let previous_project = self.project.as_ref().map(|project| {
            (
                project.directory().to_path_buf(),
                project.project_id().map(str::to_owned),
            )
        });
        self.snapshot = snapshot;
        self.can_undo = self.snapshot.can_undo();
        self.can_redo = self.snapshot.can_redo();
        self.project = self.snapshot.project().cloned();
        let project_changed = previous_project
            != self.project.as_ref().map(|project| {
                (
                    project.directory().to_path_buf(),
                    project.project_id().map(str::to_owned),
                )
            });
        self.tasks = self.snapshot.tasks().to_vec();
        prune_finished_tasks(&mut self.tasks);
        self.prune_generation_tasks(false);
        self.starting_generation_nodes.clear();
        self.approvals = self.snapshot.pending_approvals().to_vec();
        self.questions = self.snapshot.pending_questions().to_vec();
        self.document_saves = self
            .snapshot
            .documents()
            .iter()
            .map(|save| (*save.document(), save.clone()))
            .collect();
        self.semantic_candidates.clear();
        self.active_canvas = local_state_canvas(&self.handle);
        self.update_status = self.handle.update_status();
        self.refresh_semantic_snapshot();
        self.queue.clear();
        self.start_pump(events, cx);
        self.refresh_projects(cx);
        self.refresh_plugins(cx);
        if project_changed {
            self.prompt_drafts.clear();
            self.queued_generations.clear();
            cx.emit(AppStateEvent::ProjectChanged);
        }
        cx.emit(AppStateEvent::SnapshotReplaced);
        cx.emit(AppStateEvent::UpdateChanged);
        cx.notify();
    }

    pub fn refresh_projects(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.projects_generation = self.projects_generation.wrapping_add(1);
        let generation = self.projects_generation;
        let handle = self.handle.clone();
        cx.spawn(async move |this, cx| match handle.list_projects().await {
            Ok(projects) => {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |state, cx| {
                        if state.projects_generation != generation {
                            return;
                        }
                        state.projects = projects;
                        cx.emit(AppStateEvent::ProjectsListChanged);
                        cx.notify();
                    });
                }
            }
            Err(error) => {
                logging::warn!(error.code = %error.code(), "project list refresh failed");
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

pub(crate) fn is_template_path(path: &WorkspacePath) -> bool {
    path.as_str().starts_with(".agents/templates/")
        || path.as_str().starts_with(".openflow/templates/")
}

pub(crate) fn result_path_for_node(node: &app::NodeKey) -> Result<WorkspacePath, app::AppError> {
    let id = node.id().as_str();
    let prefix = match node.scope() {
        app::SymbolScope::Canvas(canvas) => format!("canvases/{canvas}/"),
        app::SymbolScope::Scratch(session) => format!(".openflow/scratch/{session}/"),
        _ => {
            return Err(app::AppError::new(app::ErrorCode::from_static(
                "app.invalid_path",
            )));
        }
    };
    WorkspacePath::parse(&format!("{prefix}results/{id}.json")).map_err(app::AppError::from)
}

pub(crate) fn canvas_scope_for_path(path: &WorkspacePath) -> Option<app::SymbolScope> {
    let text = path.as_str();
    let rest = text.strip_prefix("canvases/")?;
    let (canvas, tail) = rest.split_once('/')?;
    if tail != "canvas.json" {
        return None;
    }
    app::SymbolId::parse(canvas)
        .ok()
        .map(app::SymbolScope::Canvas)
}

fn local_state_canvas(handle: &AppHandle) -> Option<WorkspacePath> {
    let state = handle.local_project_state().ok()?;
    WorkspacePath::parse(state.last_canvas()?).ok()
}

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

fn is_generating_state(state: &app::TaskState) -> bool {
    matches!(state, app::TaskState::Queued | app::TaskState::Running)
}

pub const MAX_QUEUED_GENERATIONS: u8 = 9;

fn reset_project_generation_state(
    active_generation_tasks: &mut HashMap<app::SymbolId, app::TaskId>,
    starting_generation_nodes: &mut HashSet<app::SymbolId>,
    queued_generations: &mut HashMap<app::SymbolId, u8>,
) {
    active_generation_tasks.clear();
    starting_generation_nodes.clear();
    queued_generations.clear();
}

fn enqueue_queued_generation(
    queued: &mut HashMap<app::SymbolId, u8>,
    node: app::SymbolId,
) -> (u8, bool) {
    let count = queued.entry(node).or_insert(0);
    if *count >= MAX_QUEUED_GENERATIONS {
        return (*count, false);
    }
    *count = count.saturating_add(1);
    (*count, true)
}

fn queued_generation_count(queued: &HashMap<app::SymbolId, u8>, node: &app::SymbolId) -> u8 {
    queued.get(node).copied().unwrap_or(0)
}

fn take_queued_generation_entry(
    queued: &mut HashMap<app::SymbolId, u8>,
    node: &app::SymbolId,
) -> bool {
    let Some(count) = queued.get(node).copied() else {
        return false;
    };
    if count > 1 {
        queued.insert(node.clone(), count - 1);
    } else {
        queued.remove(node);
    }
    true
}

fn clear_queued_generation_entry(
    queued: &mut HashMap<app::SymbolId, u8>,
    node: &app::SymbolId,
) -> bool {
    queued.remove(node).is_some()
}

fn track_generation_task(
    active: &mut HashMap<app::SymbolId, app::TaskId>,
    node: app::SymbolId,
    task_id: app::TaskId,
) -> bool {
    if active.get(&node) == Some(&task_id) {
        return false;
    }
    active.insert(node, task_id);
    true
}

fn untrack_generation_task(
    active: &mut HashMap<app::SymbolId, app::TaskId>,
    node: &app::SymbolId,
    task_id: &app::TaskId,
) -> bool {
    if active.get(node) != Some(task_id) {
        return false;
    }
    active.remove(node);
    true
}

fn prune_active_generation_tasks(
    active: &mut HashMap<app::SymbolId, app::TaskId>,
    keep_missing: bool,
    task_is_active: impl Fn(&app::TaskId) -> Option<bool>,
) {
    active.retain(|_, task_id| match task_is_active(task_id) {
        Some(active) => active,
        None => keep_missing,
    });
}

fn dialog_poll_delay(attempt: u32, base: std::time::Duration) -> std::time::Duration {
    let shift = attempt.min(4);
    base.saturating_mul(1u32 << shift)
}

impl gpui_kit::EventEmitter<AppStateEvent> for AppState {}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{
        ContributionConfirmQueue, ContributionConfirmRequest, MAX_QUEUED_GENERATIONS,
        PolicyConfirmQueue, PolicyConfirmRequest, clear_queued_generation_entry,
        enqueue_queued_generation, is_finished, is_template_path, prune_active_generation_tasks,
        prune_oldest_finished, queued_generation_count, reset_project_generation_state,
        take_queued_generation_entry, track_generation_task, untrack_generation_task,
    };
    use app::{AppError, ErrorCode, SymbolId, TaskId, TaskState, WorkspacePath};

    fn test_error() -> AppError {
        AppError::new(ErrorCode::from_static("ui.task_pruning"))
    }

    #[test]
    fn only_template_paths_are_flagged() {
        let project = WorkspacePath::parse(".agents/templates/lighting/neon-rain.md")
            .expect("project template path");
        let legacy = WorkspacePath::parse(".openflow/templates/lighting/neon-rain.md")
            .expect("legacy template path");
        let document = WorkspacePath::parse("docs/neon-rain.md").expect("document path");
        assert!(is_template_path(&project));
        assert!(is_template_path(&legacy));
        assert!(!is_template_path(&document));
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

    #[test]
    fn generation_registration_tracks_one_task_per_node_and_clears_only_its_owner() {
        let node = SymbolId::parse("shot").expect("node");
        let first = TaskId::new();
        let second = TaskId::new();
        let mut active = HashMap::new();
        assert!(track_generation_task(
            &mut active,
            node.clone(),
            first.clone()
        ));
        assert!(!track_generation_task(
            &mut active,
            node.clone(),
            first.clone()
        ));
        assert_eq!(active.get(&node), Some(&first));
        assert!(!untrack_generation_task(&mut active, &node, &second));
        assert_eq!(active.len(), 1);
        assert!(untrack_generation_task(&mut active, &node, &first));
        assert!(active.is_empty());
    }

    #[test]
    fn generation_entries_prune_when_their_task_reaches_a_terminal_state() {
        let shot = SymbolId::parse("shot").expect("shot");
        let hero = SymbolId::parse("hero").expect("hero");
        let voice = SymbolId::parse("voice").expect("voice");
        let running = TaskId::new();
        let queued = TaskId::new();
        let finished = TaskId::new();
        let mut active = HashMap::from([
            (shot.clone(), running.clone()),
            (hero.clone(), queued.clone()),
            (voice.clone(), finished.clone()),
        ]);
        let states = HashMap::from([
            (running.clone(), TaskState::Running),
            (queued.clone(), TaskState::Queued),
            (finished.clone(), TaskState::Succeeded),
        ]);
        prune_active_generation_tasks(&mut active, true, |task_id| {
            states
                .get(task_id)
                .map(|state| matches!(state, TaskState::Queued | TaskState::Running))
        });
        assert_eq!(active.get(&shot), Some(&running));
        assert_eq!(active.get(&hero), Some(&queued));
        assert!(!active.contains_key(&voice));
        prune_active_generation_tasks(&mut active, false, |task_id| {
            states
                .get(task_id)
                .map(|state| matches!(state, TaskState::Queued | TaskState::Running))
        });
        assert_eq!(active.len(), 2);
        let unknown = TaskId::new();
        active.insert(shot.clone(), unknown);
        prune_active_generation_tasks(&mut active, false, |task_id| {
            states
                .get(task_id)
                .map(|state| matches!(state, TaskState::Queued | TaskState::Running))
        });
        assert!(!active.contains_key(&shot));
    }

    #[test]
    fn queued_generation_enqueue_increments_up_to_the_limit() {
        let node = SymbolId::parse("shot").expect("node");
        let mut queued = HashMap::new();
        assert_eq!(
            enqueue_queued_generation(&mut queued, node.clone()),
            (1, true)
        );
        assert_eq!(
            enqueue_queued_generation(&mut queued, node.clone()),
            (2, true)
        );
        assert_eq!(queued_generation_count(&queued, &node), 2);
        for _ in 0..20 {
            enqueue_queued_generation(&mut queued, node.clone());
        }
        assert_eq!(
            queued_generation_count(&queued, &node),
            MAX_QUEUED_GENERATIONS
        );
        assert_eq!(
            enqueue_queued_generation(&mut queued, node),
            (MAX_QUEUED_GENERATIONS, false)
        );
    }

    #[test]
    fn taking_a_queued_generation_decrements_and_reports_zero() {
        let node = SymbolId::parse("shot").expect("node");
        let mut queued = HashMap::new();
        assert!(!take_queued_generation_entry(&mut queued, &node));
        enqueue_queued_generation(&mut queued, node.clone());
        enqueue_queued_generation(&mut queued, node.clone());
        assert!(take_queued_generation_entry(&mut queued, &node));
        assert_eq!(queued_generation_count(&queued, &node), 1);
        assert!(take_queued_generation_entry(&mut queued, &node));
        assert_eq!(queued_generation_count(&queued, &node), 0);
        assert!(!take_queued_generation_entry(&mut queued, &node));
    }

    #[test]
    fn clearing_queued_generations_resets_only_that_node() {
        let node = SymbolId::parse("shot").expect("node");
        let other = SymbolId::parse("hero").expect("other");
        let mut queued = HashMap::new();
        enqueue_queued_generation(&mut queued, node.clone());
        enqueue_queued_generation(&mut queued, other.clone());
        assert!(clear_queued_generation_entry(&mut queued, &node));
        assert_eq!(queued_generation_count(&queued, &node), 0);
        assert_eq!(queued_generation_count(&queued, &other), 1);
        assert!(!clear_queued_generation_entry(&mut queued, &node));
    }

    #[test]
    fn project_change_clears_queued_generations() {
        let node = SymbolId::parse("shot").expect("node");
        let mut active = HashMap::from([(node.clone(), TaskId::new())]);
        let mut starting = HashSet::from([node.clone()]);
        let mut queued = HashMap::from([(node, 2)]);
        reset_project_generation_state(&mut active, &mut starting, &mut queued);
        assert!(active.is_empty());
        assert!(starting.is_empty());
        assert!(queued.is_empty());
    }

    #[test]
    fn contribution_confirmations_queue_and_finish_once() {
        let mut queue = ContributionConfirmQueue::default();
        queue.enqueue(ContributionConfirmRequest {
            request_id: "first".to_owned(),
            plugin_name: "First Plugin".to_owned(),
            kinds: Vec::new(),
        });
        queue.enqueue(ContributionConfirmRequest {
            request_id: "second".to_owned(),
            plugin_name: "Second Plugin".to_owned(),
            kinds: Vec::new(),
        });
        let first = queue.take_next().expect("first request");
        assert_eq!(first.request_id, "first");
        queue.requeue(first);
        let first = queue.take_next().expect("requeued first request");
        assert_eq!(first.request_id, "first");
        assert!(queue.take_next().is_none());
        assert!(!queue.finish("second"));
        assert!(queue.finish("first"));
        assert!(!queue.finish("first"));
        let second = queue.take_next().expect("second request");
        assert_eq!(second.request_id, "second");
        assert!(queue.finish("second"));
        assert!(queue.take_next().is_none());
    }

    #[test]
    fn policy_confirmations_queue_in_order_and_requeue() {
        let mut queue = PolicyConfirmQueue::default();
        queue.enqueue(PolicyConfirmRequest {
            confirmation_id: "first".to_owned(),
            plugin_name: "First Plugin".to_owned(),
            changes: Vec::new(),
        });
        queue.enqueue(PolicyConfirmRequest {
            confirmation_id: "second".to_owned(),
            plugin_name: "Second Plugin".to_owned(),
            changes: Vec::new(),
        });
        let first = queue.take_next().expect("first request");
        assert_eq!(first.confirmation_id, "first");
        queue.requeue(first);
        let first = queue.take_next().expect("requeued first request");
        assert_eq!(first.confirmation_id, "first");
        let second = queue.take_next().expect("second request");
        assert_eq!(second.confirmation_id, "second");
        assert!(queue.take_next().is_none());
    }
}
