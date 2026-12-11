use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::time::Instant;

use agent::{ModelResolveRequest, ModelResolver, ModelStream};
use providers::{
    AudioRequest, GeneratedMedia, ImageRequest, MediaCheckpoint, MediaClient, MediaInput,
    MediaRequest, MediaSelection, MediaSource, Message, MessageBlock, MessageRole, PriceReference,
    PriceRequest, ProviderError, ProviderPrice, TaskCheckpointSink, TextEvent, TextRequest,
    TextRequestLimits, VideoRequest, quote_total,
};
use serde_json::{Map, Value};
use types::{CancellationToken, TaskId};
use uuid::Uuid;
use workspace::WriteMode;

use crate::adapters::media_provider_plugin::{
    assemble_media_registry, load_or_create_connection_key,
};
use crate::adapters::model_stream::{AppModelResolver, AppModelStream};
use crate::tasks::{TaskDescriptor, TaskRetryInput};
use crate::*;

const MAX_RUN_CONCURRENCY: usize = 4;
const QUOTE_TIMEOUT: Duration = Duration::from_secs(8);
const QUOTE_SUCCESS_TTL: Duration = Duration::from_secs(30);
const QUOTE_FAILURE_TTL: Duration = Duration::from_secs(5);
const QUOTE_CACHE_LIMIT: usize = 500;

#[derive(Default)]
pub(crate) struct QuoteCache {
    entries: HashMap<String, CachedQuote>,
}

struct CachedQuote {
    price: Option<ProviderPrice>,
    success: bool,
    at: Instant,
}

impl QuoteCache {
    fn get(&self, key: &str) -> Option<Option<ProviderPrice>> {
        let entry = self.entries.get(key)?;
        let ttl = if entry.success {
            QUOTE_SUCCESS_TTL
        } else {
            QUOTE_FAILURE_TTL
        };
        if entry.at.elapsed() > ttl {
            return None;
        }
        Some(entry.price.clone())
    }

    fn insert(&mut self, key: String, price: Option<ProviderPrice>, success: bool) {
        if self.entries.len() >= QUOTE_CACHE_LIMIT && !self.entries.contains_key(&key) {
            self.entries.clear();
        }
        self.entries.insert(
            key,
            CachedQuote {
                price,
                success,
                at: Instant::now(),
            },
        );
    }
}

pub(crate) type NodeRunStates = HashMap<(CanvasId, NodeId), NodeRunState>;

static ACTIVE_RUNS: OnceLock<std::sync::Mutex<HashMap<(usize, CanvasId), ActiveRun>>> =
    OnceLock::new();

pub(crate) fn clear_active_runs_for_app(app_key: usize) {
    if let Some(runs) = ACTIVE_RUNS.get() {
        runs.lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|(owner, _), _| *owner != app_key);
    }
}
#[cfg(test)]
pub(crate) fn insert_active_run_for_test(
    handle: &AppHandle,
    canvas: CanvasId,
    project_id: u64,
    task_id: TaskId,
    execution_id: u64,
) {
    ACTIVE_RUNS
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(
            (handle.active_run_app_key(), canvas),
            ActiveRun {
                project_id,
                task_id,
                execution_id,
            },
        );
}

static APPROVAL_LOCKS: OnceLock<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    OnceLock::new();

struct ActiveRun {
    project_id: u64,
    task_id: TaskId,
    execution_id: u64,
}

impl AppHandle {
    pub fn run_canvas(
        &self,
        canvas: &CanvasId,
        scope: RunScope,
    ) -> Result<TaskHandle<CanvasRunOutput>, AppError> {
        self.state().available()?;
        let slot = self.canvas_slot(canvas)?;
        let view = (*slot.shared_view()).clone();
        let (project_id, project_name, project_summary) = {
            let state = self.state();
            let project = state.project()?;
            (
                project.id,
                project.summary.name().to_owned(),
                project.summary.clone(),
            )
        };
        let plan = build_plan(&view, &scope)?;
        let name = view
            .path()
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or(view.path().as_str())
            .to_owned();
        let descriptor = TaskDescriptor::new(TaskType::CanvasRun)
            .named(name)
            .with_source(TaskSource::project(project_id, project_name).with_canvas(*canvas))
            .with_retry(TaskRetryInput::CanvasRun {
                canvas: *canvas,
                scope: scope.clone(),
            });
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            descriptor,
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app_key = self.active_run_app_key();
        ACTIVE_RUNS
            .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                (app_key, *canvas),
                ActiveRun {
                    project_id,
                    task_id: task_id.clone(),
                    execution_id,
                },
            );
        let app = self.clone();
        let canvas = *canvas;
        self.0.runtime.spawn(async move {
            let outcome = app
                .execute_plan(
                    canvas,
                    project_id,
                    project_summary,
                    task_id.clone(),
                    execution_id,
                    cancel.clone(),
                    view,
                    plan,
                )
                .await;
            let terminal = if cancel.is_cancelled() {
                TaskState::Cancelled
            } else {
                match &outcome {
                    Ok(_) => TaskState::Succeeded,
                    Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
                    Err(error) => TaskState::Failed(error.clone()),
                }
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            let mut active_runs = ACTIVE_RUNS
                .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if active_runs
                .get(&(app_key, canvas))
                .is_some_and(|run| run.execution_id == execution_id)
            {
                active_runs.remove(&(app_key, canvas));
            }
            drop(active_runs);
            drop(result_tx.send(outcome));
        });
        Ok(task_handle)
    }

    pub fn node_run_states(
        &self,
        canvas: &CanvasId,
    ) -> Result<Vec<(NodeId, NodeRunState)>, AppError> {
        let state = self.state();
        let project = state.project()?;
        if !project.canvases.contains_key(canvas) {
            return Err(app_error("app.not_found"));
        }
        Ok(project
            .node_runs
            .iter()
            .filter(|((candidate, _), _)| candidate == canvas)
            .map(|((_, node), state)| (node.clone(), state.clone()))
            .collect())
    }

    pub fn quote_generation(
        &self,
        request: GenerationRequest,
        fresh: bool,
    ) -> Result<TaskHandle<Option<ProviderPrice>>, AppError> {
        self.state().available()?;
        let registration = self.register_task_with(
            TaskId::new(),
            None,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::Quote),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            let started = Instant::now();
            let outcome = quote_inner(&app, request, fresh, cancel).await;
            let terminal = match &outcome {
                Ok(_) => TaskState::Succeeded,
                Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
                Err(error) => TaskState::Failed(error.clone()),
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::debug!(
                task_id = %task_id,
                duration_ms = started.elapsed().as_millis() as u64,
                "media quote finished"
            );
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    fn active_run_app_key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    pub(crate) fn cancel_for_canvas(&self, canvas: CanvasId) {
        let app_key = self.active_run_app_key();
        let active = ACTIVE_RUNS
            .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&(app_key, canvas));
        if let Some(active) = active {
            let _ = self.cancel_task_execution(&active.task_id, active.execution_id);
        }
    }

    pub(crate) fn cancel_all_for_project(&self, project_id: u64) {
        let app_key = self.active_run_app_key();
        let runs = ACTIVE_RUNS
            .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|((owner, _), run)| *owner == app_key && run.project_id == project_id)
            .map(|((_, canvas), run)| (*canvas, run.task_id.clone(), run.execution_id))
            .collect::<Vec<_>>();
        for (canvas, task_id, execution_id) in runs {
            let _ = self.cancel_task_execution(&task_id, execution_id);
            ACTIVE_RUNS
                .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&(app_key, canvas));
        }
    }

    pub(crate) async fn resume_pending_node_tasks(&self, canvas: CanvasId) {
        let Ok(slot) = self.canvas_slot(&canvas) else {
            return;
        };
        let view = slot.shared_view();
        let tasks = view
            .document()
            .nodes()
            .iter()
            .filter_map(|node| pending_media_task(node).map(|task| (node.id().clone(), task)))
            .collect::<Vec<_>>();
        for (node, task) in tasks {
            let app = self.clone();
            self.0.runtime.spawn(async move {
                let handle = match app.resume_generation(&task) {
                    Ok(handle) => handle,
                    Err(_) => return,
                };
                let outcome = match handle.result().await {
                    Ok(output) => output,
                    Err(_) => return,
                };
                if let Err(error) = app.attach_media(canvas, &node, &outcome.media).await {
                    logging::warn!(error.code = %error.code(), "resumed media attachment failed");
                }
                if let Err(error) = app.save_canvas(&canvas, None).await {
                    logging::warn!(error.code = %error.code(), "resumed media save failed");
                }
            });
        }
    }
}

struct Plan {
    order: Vec<NodeId>,
    nodes: HashMap<NodeId, canvas::Node>,
    upstream: HashMap<NodeId, Vec<NodeId>>,
    runnable: HashSet<NodeId>,
    states: HashMap<NodeId, NodeRunState>,
}

fn build_plan(view: &CanvasView, scope: &RunScope) -> Result<Plan, AppError> {
    let document = view.document();
    let nodes = document
        .nodes()
        .iter()
        .map(|node| (node.id().clone(), node.as_ref().clone()))
        .collect::<HashMap<_, _>>();
    let mut selected = HashSet::new();
    match scope {
        RunScope::All => selected.extend(nodes.keys().cloned()),
        RunScope::Node(node) => {
            if !nodes.contains_key(node) {
                return Err(app_error("app.not_found"));
            }
            selected.insert(node.clone());
        }
        RunScope::Downstream(node) => {
            if !nodes.contains_key(node) {
                return Err(app_error("app.not_found"));
            }
            let mut queue = VecDeque::from([node.clone()]);
            while let Some(current) = queue.pop_front() {
                if !selected.insert(current.clone()) {
                    continue;
                }
                for edge in document.edges() {
                    if edge.source() == &current {
                        queue.push_back(edge.target().clone());
                    }
                }
            }
        }
    }
    let mut upstream: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    for node in &selected {
        let sources = document
            .edges()
            .iter()
            .filter(|edge| edge.target() == node)
            .map(|edge| edge.source().clone())
            .filter(|source| selected.contains(source))
            .collect::<Vec<_>>();
        upstream.insert(node.clone(), sources);
    }
    let order = topological(&selected, &upstream)?;
    let mut runnable = HashSet::new();
    let mut states = HashMap::new();
    for (id, node) in &nodes {
        if !selected.contains(id) {
            continue;
        }
        if is_runnable(node) {
            runnable.insert(id.clone());
            states.insert(id.clone(), NodeRunState::Waiting);
        } else {
            states.insert(id.clone(), NodeRunState::Skipped);
        }
    }
    if let RunScope::Node(node) = scope {
        if !runnable.contains(node) {
            return Err(app_error("app.node_not_runnable"));
        }
        let state = &states[node];
        if matches!(state, NodeRunState::Running { .. }) {
            return Err(app_error("app.node_running"));
        }
    }
    Ok(Plan {
        order,
        nodes,
        upstream,
        runnable,
        states,
    })
}

fn topological(
    selected: &HashSet<NodeId>,
    upstream: &HashMap<NodeId, Vec<NodeId>>,
) -> Result<Vec<NodeId>, AppError> {
    let mut indegree = selected
        .iter()
        .map(|node| (node.clone(), 0usize))
        .collect::<HashMap<_, _>>();
    let mut downstream: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    for (node, sources) in upstream {
        indegree.insert(node.clone(), sources.len());
        for source in sources {
            downstream
                .entry(source.clone())
                .or_default()
                .push(node.clone());
        }
    }
    let mut queue = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(node, _)| node.clone())
        .collect::<VecDeque<_>>();
    let mut order = Vec::new();
    while let Some(node) = queue.pop_front() {
        order.push(node.clone());
        if let Some(targets) = downstream.get(&node) {
            for target in targets {
                if let Some(degree) = indegree.get_mut(target) {
                    *degree -= 1;
                    if *degree == 0 {
                        queue.push_back(target.clone());
                    }
                }
            }
        }
    }
    if order.len() != selected.len() {
        return Err(app_error("app.canvas_cycle"));
    }
    Ok(order)
}

fn is_runnable(node: &canvas::Node) -> bool {
    let data = node.data().and_then(Value::as_object);
    match node.node_type() {
        Some("remote-textNode") => data.is_some_and(|data| {
            data.get("prompt")
                .and_then(Value::as_str)
                .is_some_and(|prompt| !prompt.trim().is_empty())
                && data.get("model").is_some()
        }),
        Some("remote-imageGenerationNode")
        | Some("remote-videoGenerationNode")
        | Some("remote-audioGenerationNode") => data.is_some_and(|data| {
            data.get("prompt")
                .and_then(Value::as_str)
                .is_some_and(|prompt| !prompt.trim().is_empty())
                && data.get("model").is_some()
        }),
        Some(_) | None => false,
    }
}

impl AppHandle {
    #[expect(
        clippy::too_many_arguments,
        reason = "canvas run binds explicit session and task scope"
    )]
    async fn execute_plan(
        &self,
        canvas: CanvasId,
        project_id: u64,
        project_summary: ProjectSummary,
        task_id: TaskId,
        execution_id: u64,
        cancel: CancellationToken,
        mut view: CanvasView,
        mut plan: Plan,
    ) -> Result<CanvasRunOutput, AppError> {
        if cancel.is_cancelled() {
            return self.finish_run(project_id, canvas, plan, true);
        }
        let _ = self.update_task_state(&task_id, execution_id, TaskState::Running, None);
        if !plan.runnable.is_empty() {
            let mut existing = HashSet::new();
            {
                let state = self.state();
                if let Some(project) = &state.project {
                    for node in &plan.runnable {
                        if project
                            .node_runs
                            .get(&(canvas, node.clone()))
                            .is_some_and(|state| matches!(state, NodeRunState::Running { .. }))
                        {
                            existing.insert(node.clone());
                        }
                    }
                }
            }
            for node in existing {
                plan.runnable.remove(&node);
                plan.states.insert(node.clone(), NodeRunState::Blocked);
            }
        }
        for node in &plan.order {
            if let Some(state) = plan.states.get(node).cloned() {
                self.emit_node_run_progress(canvas, node.clone(), state, false);
            }
        }
        let mut pending = plan.runnable.clone();
        while !pending.is_empty() {
            if cancel.is_cancelled() {
                for node in pending {
                    plan.states.insert(node.clone(), NodeRunState::Cancelled);
                    self.emit_node_run_progress(canvas, node, NodeRunState::Cancelled, false);
                }
                return self.finish_run(project_id, canvas, plan, true);
            }
            let mut ready = Vec::new();
            let mut blocked = Vec::new();
            for node in &pending {
                let sources = plan.upstream.get(node).cloned().unwrap_or_default();
                let mut all_done = true;
                let mut is_blocked = false;
                for source in &sources {
                    if !plan.runnable.contains(source) {
                        continue;
                    }
                    match plan.states.get(source) {
                        Some(NodeRunState::Succeeded) => {}
                        Some(NodeRunState::Skipped) => {}
                        Some(
                            NodeRunState::Failed(_)
                            | NodeRunState::ResultUnknown { .. }
                            | NodeRunState::Blocked
                            | NodeRunState::Cancelled,
                        ) => {
                            is_blocked = true;
                        }
                        Some(NodeRunState::Waiting | NodeRunState::Running { .. }) | None => {
                            all_done = false;
                        }
                    }
                }
                if is_blocked {
                    blocked.push(node.clone());
                } else if all_done {
                    ready.push(node.clone());
                }
            }
            for node in blocked {
                pending.remove(&node);
                plan.states.insert(node.clone(), NodeRunState::Blocked);
                self.emit_node_run_progress(canvas, node, NodeRunState::Blocked, false);
            }
            let batch = ready
                .into_iter()
                .take(MAX_RUN_CONCURRENCY)
                .collect::<Vec<_>>();
            for node in &batch {
                pending.remove(node);
                plan.states.insert(
                    node.clone(),
                    NodeRunState::Running {
                        task: None,
                        progress: None,
                    },
                );
                self.emit_node_run_progress(
                    canvas,
                    node.clone(),
                    NodeRunState::Running {
                        task: None,
                        progress: None,
                    },
                    false,
                );
            }
            if batch.is_empty() {
                for node in pending {
                    plan.states.insert(node.clone(), NodeRunState::Blocked);
                    self.emit_node_run_progress(canvas, node, NodeRunState::Blocked, false);
                }
                break;
            }
            if let Ok(slot) = self.canvas_slot(&canvas) {
                view = (*slot.shared_view()).clone();
            }
            let mut join = tokio::task::JoinSet::new();
            for node in batch {
                let app = self.clone();
                let view = view.clone();
                let task_id = task_id.clone();
                let project_summary = project_summary.clone();
                let node_state = view
                    .document()
                    .node(&node)
                    .cloned()
                    .or_else(|| plan.nodes.get(&node).cloned());
                let cancel = cancel.clone();
                join.spawn(async move {
                    let state = match node_state {
                        Some(node) => {
                            app.run_node(
                                canvas,
                                project_id,
                                project_summary,
                                task_id,
                                execution_id,
                                cancel,
                                view,
                                node,
                            )
                            .await
                        }
                        None => NodeRunState::Failed(app_error("app.not_found")),
                    };
                    (node, state)
                });
            }
            while let Some(result) = join.join_next().await {
                let (node, state) = match result {
                    Ok(result) => result,
                    Err(error) => return Err(join_error(error)),
                };
                plan.states.insert(node.clone(), state.clone());
                self.emit_node_run_progress(canvas, node.clone(), state.clone(), false);
                if let NodeRunState::Failed(error) = &state {
                    logging::warn!(
                        task_id = %task_id,
                        node_id = %plan.nodes.get(&node).map(|node| node.id()).cloned().unwrap_or_else(|| node.clone()),
                        error.code = %error.code(),
                        "canvas node failed"
                    );
                }
            }
        }
        self.finish_run(project_id, canvas, plan, cancel.is_cancelled())
    }

    fn finish_run(
        &self,
        _project_id: u64,
        _canvas: CanvasId,
        plan: Plan,
        _cancelled: bool,
    ) -> Result<CanvasRunOutput, AppError> {
        let nodes = plan
            .order
            .iter()
            .filter_map(|node| {
                plan.states
                    .get(node)
                    .map(|state| (node.clone(), state.clone()))
            })
            .collect::<Vec<_>>();
        Ok(CanvasRunOutput { nodes })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "node execution binds canvas, task and project scope"
    )]
    async fn run_node(
        &self,
        canvas: CanvasId,
        project_id: u64,
        project_summary: ProjectSummary,
        task_id: TaskId,
        execution_id: u64,
        cancel: CancellationToken,
        view: CanvasView,
        node: canvas::Node,
    ) -> NodeRunState {
        let inputs = match gather_inputs(self, &view.document_snapshot(), &node, &cancel).await {
            Ok(inputs) => inputs,
            Err(error) => return NodeRunState::Failed(error),
        };
        match node.node_type() {
            Some("remote-textNode") => {
                self.run_text_node(canvas, &view, &node, inputs, cancel, task_id)
                    .await
            }
            Some("remote-imageGenerationNode")
            | Some("remote-videoGenerationNode")
            | Some("remote-audioGenerationNode") => {
                self.run_media_node(
                    canvas,
                    project_id,
                    project_summary,
                    task_id,
                    execution_id,
                    &view,
                    &node,
                    inputs,
                    cancel,
                )
                .await
            }
            _ => NodeRunState::Skipped,
        }
    }

    async fn run_text_node(
        &self,
        canvas: CanvasId,
        _view: &CanvasView,
        node: &canvas::Node,
        inputs: Vec<InputValue>,
        cancel: CancellationToken,
        task_id: TaskId,
    ) -> NodeRunState {
        let request = match text_request(node, inputs) {
            Ok(request) => request,
            Err(error) => return NodeRunState::Failed(error),
        };
        let (provider, model) = match node_model(node) {
            Some(selection) => selection,
            None => return NodeRunState::Failed(app_error("app.node_not_runnable")),
        };
        let resolver = AppModelResolver::new(Arc::downgrade(&self.0));
        let selection = match ModelResolver::resolve(
            &resolver,
            ModelResolveRequest::new(provider, model),
            cancel.clone(),
        )
        .await
        {
            Ok(selection) => selection,
            Err(error) => return NodeRunState::Failed(error.into()),
        };
        let stream = AppModelStream::new(Arc::downgrade(&self.0));
        let mut events = match stream.stream(selection, request, cancel.clone()).await {
            Ok(events) => events,
            Err(error) => {
                if matches!(error, ProviderError::Cancelled) {
                    return NodeRunState::Cancelled;
                }
                return NodeRunState::Failed(error.into());
            }
        };
        let mut text = String::new();
        let mut last_patch = Instant::now();
        while let Some(event) = next_event(&mut events).await {
            if cancel.is_cancelled() {
                return NodeRunState::Cancelled;
            }
            match event {
                Ok(TextEvent::TextDelta { text: delta, .. }) => {
                    text.push_str(&delta);
                    self.emit_node_run_progress(
                        canvas,
                        node.id().clone(),
                        NodeRunState::Running {
                            task: Some(task_id.clone()),
                            progress: Some(
                                TaskProgress::new(task_id.clone())
                                    .with_stage(StageCode::from_static("app.canvas_run")),
                            ),
                        },
                        true,
                    );
                    if last_patch.elapsed() >= Duration::from_millis(250) {
                        if let Err(error) = self
                            .patch_node_data(
                                canvas,
                                node,
                                Map::from_iter([(
                                    "textSnapshot".to_owned(),
                                    Value::String(text.clone()),
                                )]),
                            )
                            .await
                        {
                            return NodeRunState::Failed(error);
                        }
                        last_patch = Instant::now();
                    }
                }
                Ok(TextEvent::ThinkingDelta { .. })
                | Ok(TextEvent::ReasoningReplay { .. })
                | Ok(TextEvent::ToolCallStarted { .. })
                | Ok(TextEvent::ToolCallArguments { .. })
                | Ok(TextEvent::ToolCallFinished { .. })
                | Ok(TextEvent::Usage(_))
                | Ok(TextEvent::Finished { .. }) => {}
                Err(ProviderError::Cancelled) => return NodeRunState::Cancelled,
                Err(error) => return NodeRunState::Failed(error.into()),
                Ok(_) => {}
            }
        }
        if cancel.is_cancelled() {
            return NodeRunState::Cancelled;
        }
        let Some(workspace) = self.project_workspace() else {
            return NodeRunState::Failed(app_error("app.no_project"));
        };
        let Some(directory) = WorkspacePath::parse(&format!("assets/{}", node.id())).ok() else {
            return NodeRunState::Failed(app_error("app.invalid_path"));
        };
        if let Err(error) = workspace.create_directory(&directory).await {
            return NodeRunState::Failed(error.into());
        }
        let Some(path) = WorkspacePath::parse(&format!("assets/{}/content.md", node.id())).ok()
        else {
            return NodeRunState::Failed(app_error("app.invalid_path"));
        };
        if let Err(error) = workspace
            .write(
                &path,
                text.as_bytes(),
                WriteMode::Overwrite { expected: None },
            )
            .await
        {
            return NodeRunState::Failed(error.into());
        }
        if let Err(error) = self
            .patch_node_data(
                canvas,
                node,
                Map::from_iter([
                    (
                        "textPath".to_owned(),
                        Value::String(path.as_str().to_owned()),
                    ),
                    ("textSnapshot".to_owned(), Value::String(text)),
                ]),
            )
            .await
        {
            return NodeRunState::Failed(error);
        }
        if let Err(error) = self.save_canvas(&canvas, None).await {
            return NodeRunState::Failed(error);
        }
        NodeRunState::Succeeded
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "media node execution binds canvas, task and project scope"
    )]
    async fn run_media_node(
        &self,
        canvas: CanvasId,
        project_id: u64,
        project_summary: ProjectSummary,
        task_id: TaskId,
        execution_id: u64,
        _view: &CanvasView,
        node: &canvas::Node,
        inputs: Vec<InputValue>,
        cancel: CancellationToken,
    ) -> NodeRunState {
        let request = match media_request(node, inputs) {
            Ok(request) => request,
            Err(error) => return NodeRunState::Failed(error),
        };
        if let Err(error) = self
            .patch_node_data(
                canvas,
                node,
                Map::from_iter([(
                    "mediaTask".to_owned(),
                    serde_json::json!({"id": task_id.as_str(), "status": "submitting"}),
                )]),
            )
            .await
        {
            return NodeRunState::Failed(error);
        }
        let provider = request.selection().provider_id.clone();
        let reminder = self.cost_reminder(&provider);
        if reminder.enabled {
            let quote_handle = match self.quote_generation(
                GenerationRequest::new(request.clone()).with_target(canvas, node.id().clone()),
                false,
            ) {
                Ok(handle) => handle,
                Err(error) => return NodeRunState::Failed(error),
            };
            let price = match quote_handle.result().await {
                Ok(price) => price,
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        node_id = %node.id(),
                        error.code = %error.code(),
                        "media quote failed"
                    );
                    None
                }
            };
            if let Some(price) = price {
                let total = price
                    .total_amount
                    .or_else(|| quote_total(&price.price, &price.tips));
                if let Some(total) = total
                    && total > reminder.amount
                {
                    let lock = approval_lock(&provider);
                    let _guard = lock.lock().await;
                    let reminder = self.cost_reminder(&provider);
                    if reminder.enabled {
                        if cancel.is_cancelled() {
                            return NodeRunState::Cancelled;
                        }
                        let (_, receiver) = self.register_generation_cost_approval(
                            project_id,
                            project_summary.clone(),
                            task_id.clone(),
                            execution_id,
                            ApprovalRequest::GenerationCost {
                                canvas,
                                node: node.id().clone(),
                                provider: provider.clone(),
                                total,
                                price: price.price.clone(),
                                reminder: reminder.clone(),
                            },
                        );
                        let decision = tokio::select! {
                            biased;
                            () = cancel.cancelled() => None,
                            result = receiver => Some(result),
                        };
                        match decision {
                            Some(Ok(Ok(ApprovalDecision::Approve))) => {}
                            Some(
                                Ok(Ok(ApprovalDecision::Deny | ApprovalDecision::Abort))
                                | Ok(Err(_)),
                            )
                            | None => {
                                if let Err(error) = self
                                    .patch_node_data(
                                        canvas,
                                        node,
                                        Map::from_iter([(
                                            "mediaTask".to_owned(),
                                            serde_json::json!({"id": task_id.as_str(), "status": "cancelled"}),
                                        )]),
                                    )
                                    .await
                                {
                                    logging::warn!(
                                        error.code = %error.code(),
                                        "media cancellation bookkeeping failed"
                                    );
                                }
                                return NodeRunState::Cancelled;
                            }
                            Some(Err(_)) => return NodeRunState::Cancelled,
                        }
                    }
                }
            }
        }
        let handle = match self
            .generate(GenerationRequest::new(request).with_target(canvas, node.id().clone()))
        {
            Ok(handle) => handle,
            Err(error) => return NodeRunState::Failed(error),
        };
        let media_task = handle.id().clone();
        let cancel_task = self.clone();
        let watcher = {
            let cancel = cancel.clone();
            let task = media_task.clone();
            tokio::spawn(async move {
                cancel.cancelled().await;
                if let Err(error) = cancel_task.cancel(&task) {
                    logging::debug!(error.code = %error.code(), "media run cancellation skipped");
                }
            })
        };
        let outcome = handle.result().await;
        watcher.abort();
        let output = match outcome {
            Ok(output) => output,
            Err(error) if error.code().as_str() == "app.cancelled" => {
                return NodeRunState::Cancelled;
            }
            Err(error) => return NodeRunState::Failed(error),
        };
        if let Err(error) = self.attach_media(canvas, node.id(), &output.media).await {
            return NodeRunState::Failed(error);
        }
        if let Err(error) = self
            .patch_node_data(
                canvas,
                node,
                Map::from_iter([(
                    "mediaTask".to_owned(),
                    serde_json::json!({"id": media_task.as_str(), "status": "succeeded"}),
                )]),
            )
            .await
        {
            return NodeRunState::Failed(error);
        }
        if let Err(error) = self.save_canvas(&canvas, None).await {
            return NodeRunState::Failed(error);
        }
        NodeRunState::Succeeded
    }

    async fn patch_node_data(
        &self,
        canvas: CanvasId,
        node: &canvas::Node,
        set: Map<String, Value>,
    ) -> Result<(), AppError> {
        let slot = self.canvas_slot(&canvas)?;
        let current = slot.shared_view();
        let current_node = current
            .document()
            .node(node.id())
            .ok_or_else(|| app_error("app.not_found"))?;
        let mut data = current_node
            .data()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (key, value) in set {
            data.insert(key, value);
        }
        self.apply_canvas(
            &canvas,
            CanvasCommand::UpdateNodeData {
                id: node.id().clone(),
                data: Value::Object(data),
            },
        )
        .await
        .map(|_| ())
    }

    async fn attach_media(
        &self,
        canvas: CanvasId,
        node: &NodeId,
        media: &[GeneratedMedia],
    ) -> Result<(), AppError> {
        let workspace = self
            .project_workspace()
            .ok_or_else(|| app_error("app.no_project"))?;
        let slot = self.canvas_slot(&canvas)?;
        let view = slot.shared_view();
        let Some(node) = view.document().node(node).cloned() else {
            return Err(app_error("app.not_found"));
        };
        let Some(item) = media.iter().min_by_key(|item| item.index) else {
            return Err(app_error("app.node_input_missing"));
        };
        let (url, mime_type) = match &item.source {
            MediaSource::Bytes(bytes) => {
                let extension = extension_for_mime(&item.mime_type);
                let path = WorkspacePath::parse(&format!(
                    "assets/{}/{}.{}",
                    node.id(),
                    Uuid::new_v4(),
                    extension
                ))
                .map_err(AppError::from)?;
                workspace.write(&path, bytes, WriteMode::CreateNew).await?;
                (path.as_str().to_owned(), item.mime_type.clone())
            }
            MediaSource::Url(url) => (url.to_string(), item.mime_type.clone()),
            _ => return Err(app_error("app.node_input_missing")),
        };
        let key = item.kind.as_str().to_owned();
        let data_type = match item.kind {
            providers::MediaType::Image => "IMAGE",
            providers::MediaType::Video => "VIDEO",
            providers::MediaType::Audio => "AUDIO",
            _ => "FILE",
        };
        let mut data = node
            .data()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut outputs = data
            .get("outputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        outputs.insert(
            key,
            serde_json::json!({
                "dataType": data_type,
                "value": {"url": url, "mimeType": mime_type},
            }),
        );
        data.insert("outputs".to_owned(), Value::Object(outputs));
        self.apply_canvas(
            &canvas,
            CanvasCommand::UpdateNodeData {
                id: node.id().clone(),
                data: Value::Object(data),
            },
        )
        .await?;
        Ok(())
    }

    fn project_workspace(&self) -> Option<Workspace> {
        self.state()
            .project
            .as_ref()
            .map(|project| project.workspace.clone())
    }

    fn cost_reminder(&self, provider: &str) -> CostReminder {
        let Some(store) = &self.0.settings else {
            return CostReminder::default();
        };
        let snapshot = store.snapshot();
        let value = snapshot
            .get("settings")
            .and_then(|settings| settings.get("mediaCostReminders"))
            .and_then(|reminders| reminders.get(provider))
            .or_else(|| {
                snapshot
                    .get("mediaCostReminders")
                    .and_then(|reminders| reminders.get(provider))
            })
            .and_then(Value::as_object);
        let enabled = value
            .and_then(|value| value.get("remindersEnabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let amount = value
            .and_then(|value| value.get("reminderAmount"))
            .and_then(Value::as_f64)
            .filter(|amount| amount.is_finite() && *amount >= 0.0)
            .unwrap_or(30.0);
        CostReminder::new(enabled, amount)
    }
}

trait DocumentSnapshot {
    fn document_snapshot(&self) -> Arc<CanvasDocument>;
}

impl DocumentSnapshot for CanvasView {
    fn document_snapshot(&self) -> Arc<CanvasDocument> {
        self.shared_document()
    }
}

struct InputValue {
    data_type: String,
    value: Value,
    input: Option<MediaInput>,
    text: Option<String>,
}

async fn gather_inputs(
    app: &AppHandle,
    document: &CanvasDocument,
    node: &canvas::Node,
    cancel: &CancellationToken,
) -> Result<Vec<InputValue>, AppError> {
    let mut edges = document
        .edges()
        .iter()
        .filter(|edge| edge.target() == node.id())
        .filter(|edge| edge.target_handle() == Some("in") || edge.target_handle().is_none())
        .cloned()
        .collect::<Vec<_>>();
    let order = node
        .data()
        .and_then(|data| data.get("referenceOrder"))
        .and_then(|order| order.get("in"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    edges.sort_by_key(|edge| {
        order
            .iter()
            .position(|value| value.as_str() == edge.id().map(|id| id.as_str()))
            .unwrap_or(usize::MAX)
    });
    let workspace = app.project_workspace();
    let mut inputs = Vec::new();
    for edge in edges {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let Some(source) = document.node(edge.source()) else {
            return Err(app_error("app.node_input_missing"));
        };
        let output_id = edge.source_handle().unwrap_or("out");
        let Some(output) = source
            .data()
            .and_then(Value::as_object)
            .and_then(|data| data.get("outputs"))
            .and_then(Value::as_object)
            .and_then(|outputs| outputs.get(output_id))
            .and_then(Value::as_object)
        else {
            if let Some(text) = source
                .data()
                .and_then(Value::as_object)
                .and_then(|data| data.get("textSnapshot"))
                .and_then(Value::as_str)
            {
                inputs.push(InputValue {
                    data_type: "STRING".to_owned(),
                    value: Value::String(text.to_owned()),
                    input: None,
                    text: Some(text.to_owned()),
                });
                continue;
            }
            if let Some(path) = source
                .data()
                .and_then(Value::as_object)
                .and_then(|data| data.get("textPath"))
                .and_then(Value::as_str)
            {
                let Some(workspace) = &workspace else {
                    return Err(app_error("app.no_project"));
                };
                let path = WorkspacePath::parse(path)?;
                let content = workspace
                    .read_limited(&path, 400_000, cancel)
                    .await
                    .map_err(|_| app_error("app.node_input_missing"))?;
                let (bytes, _) = content.into_parts();
                let text = String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
                if text.trim().is_empty() {
                    return Err(app_error("app.node_input_missing"));
                }
                inputs.push(InputValue {
                    data_type: "STRING".to_owned(),
                    value: Value::String(text.clone()),
                    input: None,
                    text: Some(text),
                });
                continue;
            }
            return Err(app_error("app.node_input_missing"));
        };
        let data_type = output
            .get("dataType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let value = output.get("value").cloned().unwrap_or(Value::Null);
        let mut text = None;
        let mut input = None;
        if data_type == "STRING" {
            if let Some(text_value) = value.as_str() {
                if text_value.trim().is_empty() {
                    return Err(app_error("app.node_input_missing"));
                }
                text = Some(text_value.to_owned());
            } else if let Some(workspace) = &workspace {
                let path = source
                    .data()
                    .and_then(|data| data.get("textPath"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| app_error("app.node_input_missing"))?;
                let path = WorkspacePath::parse(path)?;
                let content = workspace
                    .read_limited(&path, 400_000, cancel)
                    .await
                    .map_err(|_| app_error("app.node_input_missing"))?;
                let (bytes, _) = content.into_parts();
                let text_value =
                    String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
                if text_value.trim().is_empty() {
                    return Err(app_error("app.node_input_missing"));
                }
                text = Some(text_value);
            } else {
                return Err(app_error("app.node_input_missing"));
            }
        } else if let Some(object) = value.as_object() {
            let url = object
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| app_error("app.node_input_missing"))?;
            let mime = object
                .get("mimeType")
                .and_then(Value::as_str)
                .ok_or_else(|| app_error("app.node_input_missing"))?;
            if matches!(
                data_type.as_str(),
                "IMAGE" | "MASK" | "VIDEO" | "AUDIO" | "FILE"
            ) {
                let workspace = workspace
                    .as_ref()
                    .ok_or_else(|| app_error("app.no_project"))?;
                let path = WorkspacePath::parse(url)?;
                let content = workspace.read(&path, cancel).await?;
                let (bytes, _) = content.into_parts();
                if bytes.len() as u64 > 100 * 1024 * 1024 {
                    return Err(app_error("app.file_too_large"));
                }
                input = Some(MediaInput::bytes(mime, bytes));
            }
        }
        inputs.push(InputValue {
            data_type,
            value,
            input,
            text,
        });
    }
    Ok(inputs)
}

fn text_request(node: &canvas::Node, inputs: Vec<InputValue>) -> Result<TextRequest, AppError> {
    let empty = Map::new();
    let data = node.data().and_then(Value::as_object).unwrap_or(&empty);
    let prompt = data
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or_else(|| app_error("app.node_not_runnable"))?;
    let mut blocks = vec![MessageBlock::Text(prompt.to_owned())];
    for (index, input) in inputs.into_iter().enumerate() {
        if let Some(text) = input.text {
            blocks.push(MessageBlock::Text(format!(
                "{{{{ref {}}}}}\n{}",
                index + 1,
                text
            )));
        } else if let Some(input) = input.input {
            blocks.push(MessageBlock::image(input));
        } else if input.data_type == "FILE" {
            blocks.push(MessageBlock::Text(format!(
                "{{{{ref {}}}}}\n参考文档：{}",
                index + 1,
                input.value
            )));
        }
    }
    let (_, model) = node_model(node).ok_or_else(|| app_error("app.node_not_runnable"))?;
    let request = TextRequest::new(model, vec![Message::new(MessageRole::User, blocks)]);
    request
        .validate_limits(&TextRequestLimits::node_generation())
        .map_err(AppError::from)?;
    Ok(request)
}

fn media_request(node: &canvas::Node, inputs: Vec<InputValue>) -> Result<MediaRequest, AppError> {
    let empty = Map::new();
    let data = node.data().and_then(Value::as_object).unwrap_or(&empty);
    let prompt = data
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or_else(|| app_error("app.node_not_runnable"))?;
    let selection = node_selection(node).ok_or_else(|| app_error("app.node_not_runnable"))?;
    let mut text = String::new();
    let mut images = Vec::new();
    let mut videos = Vec::new();
    let mut audios = Vec::new();
    for input in inputs {
        match input.data_type.as_str() {
            "STRING" => {
                if let Some(value) = input.text {
                    text.push_str(&value);
                    text.push('\n');
                }
            }
            "IMAGE" | "MASK" => {
                if let Some(input) = input.input {
                    images.push(input);
                }
            }
            "VIDEO" => {
                if let Some(input) = input.input {
                    videos.push(input);
                }
            }
            "AUDIO" => {
                if let Some(input) = input.input {
                    audios.push(input);
                }
            }
            _ => {}
        }
    }
    let prompt = if text.is_empty() {
        prompt.to_owned()
    } else {
        format!("{prompt}\n{text}")
    };
    match node.node_type() {
        Some("remote-imageGenerationNode") => {
            let mut request = ImageRequest::new(selection, prompt);
            request.images = images;
            request.n = data
                .get("n")
                .and_then(Value::as_u64)
                .map(|value| value as u32);
            request.ratio = data.get("ratio").and_then(Value::as_str).map(str::to_owned);
            request.size = data.get("size").and_then(Value::as_str).map(str::to_owned);
            Ok(MediaRequest::Image(request))
        }
        Some("remote-videoGenerationNode") => {
            let mut request = VideoRequest::new(selection, prompt);
            request.images = images;
            request.videos = videos;
            request.audios = audios;
            request.duration = data.get("duration").and_then(Value::as_f64);
            request.ratio = data.get("ratio").and_then(Value::as_str).map(str::to_owned);
            request.resolution = data
                .get("resolution")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Ok(MediaRequest::Video(request))
        }
        Some("remote-audioGenerationNode") => {
            let mut request = AudioRequest::new(selection, Some(prompt), None)?;
            request.images = images;
            request.voice = data.get("voice").and_then(Value::as_str).map(str::to_owned);
            request.format = data
                .get("format")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Ok(MediaRequest::Audio(request))
        }
        _ => Err(app_error("app.node_not_runnable")),
    }
}

fn node_model(node: &canvas::Node) -> Option<(String, String)> {
    let data = node.data()?.as_object()?;
    selection_from(data).map(|selection| (selection.provider_id, selection.model))
}

fn node_selection(node: &canvas::Node) -> Option<MediaSelection> {
    selection_from(node.data()?.as_object()?)
}

fn selection_from(data: &Map<String, Value>) -> Option<MediaSelection> {
    if let Some(model) = data.get("model").and_then(Value::as_object) {
        let provider = model
            .get("provider")
            .or_else(|| model.get("providerId"))
            .and_then(Value::as_str)?;
        let id = model
            .get("model")
            .or_else(|| model.get("id"))
            .and_then(Value::as_str)?;
        let mut selection = MediaSelection::new(provider, id);
        if let Some(other) = model.get("other").and_then(Value::as_object) {
            selection = selection.with_other(other.clone());
        }
        return Some(selection);
    }
    let model = data.get("model").and_then(Value::as_str)?;
    let provider = data
        .get("provider")
        .or_else(|| data.get("providerId"))
        .and_then(Value::as_str)?;
    Some(MediaSelection::new(provider, model))
}

async fn next_event(events: &mut agent::ModelEvents) -> Option<Result<TextEvent, ProviderError>> {
    use futures::StreamExt;
    events.next().await
}

async fn quote_inner(
    app: &AppHandle,
    request: GenerationRequest,
    fresh: bool,
    cancel: CancellationToken,
) -> Result<Option<ProviderPrice>, AppError> {
    let root = WorkspaceRoot::open(&app.0.data_directory).await?;
    let data_workspace = Workspace::new(root.clone());
    let key = load_or_create_connection_key(&data_workspace).await?;
    let settings = app.0.settings.as_ref().map(|store| store.snapshot());
    let hydrated = match settings.as_ref() {
        Some(settings) => Some(crate::provider_settings::hydrate_media_settings(
            app, settings,
        )?),
        None => None,
    };
    let plugins = app.0.media.plugins_snapshot();
    let assembled = assemble_media_registry(&root, hydrated.as_ref(), &key, &plugins).await?;
    let provider = request.request.selection().provider_id.clone();
    let identity = assembled
        .identities
        .get(&provider)
        .ok_or_else(|| provider_error("providers.unsupported"))?;
    let price_request = price_request(&request);
    let cache_key = format!(
        "{}:{}:{}",
        provider,
        identity.connection_revision,
        serde_json::to_string(&price_request.parameters).unwrap_or_default()
    );
    if !fresh
        && let Some(price) = app
            .0
            .quote_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&cache_key)
    {
        return Ok(price);
    }
    let client = MediaClient::new(
        assembled.registry,
        Arc::new(NoopCheckpointSink) as Arc<dyn TaskCheckpointSink>,
    )
    .map(|client| app.apply_media_download_policy(client))
    .map_err(AppError::from)?;
    price_cached(app, &client, price_request, cache_key, fresh, cancel).await
}

pub(crate) async fn price_cached(
    app: &AppHandle,
    client: &MediaClient,
    price_request: PriceRequest,
    cache_key: String,
    fresh: bool,
    cancel: CancellationToken,
) -> Result<Option<ProviderPrice>, AppError> {
    if !fresh
        && let Some(price) = app
            .0
            .quote_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&cache_key)
    {
        return Ok(price);
    }
    let result = tokio::time::timeout(QUOTE_TIMEOUT, client.price(price_request, cancel))
        .await
        .map_err(|_| provider_error("providers.network"))?
        .map_err(AppError::from);
    let (price, success) = match result {
        Ok(price) => (price, true),
        Err(error) => {
            if error.code().as_str() != "app.cancelled" {
                app.0
                    .quote_cache
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(cache_key, None, false);
            }
            return Err(error);
        }
    };
    app.0
        .quote_cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(cache_key, price.clone(), success);
    Ok(price)
}

fn price_request(request: &GenerationRequest) -> PriceRequest {
    let media = &request.request;
    let selection = media.selection();
    let mut price = PriceRequest::new(selection.provider_id.clone(), selection.model.clone());
    price.kind = Some(media.media_type());
    price.parameters = selection.other.clone();
    let inputs: &[MediaInput] = match media {
        MediaRequest::Image(request) => &request.images,
        MediaRequest::Video(request) => &request.images,
        MediaRequest::Audio(_) => &[],
        _ => &[],
    };
    for (index, input) in inputs.iter().enumerate() {
        price.references.insert(
            format!("input{index}"),
            vec![{
                let mut reference = PriceReference::default();
                reference.mime_type = input.mime_type.clone();
                reference.size_bytes = match &input.source {
                    providers::MediaInputSource::Bytes(bytes) => bytes.len() as u64,
                    _ => 0,
                };
                reference
            }],
        );
    }
    price
}

struct NoopCheckpointSink;

impl TaskCheckpointSink for NoopCheckpointSink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> crate::PortFuture<'a, Result<(), ProviderError>> {
        Box::pin(async { Ok(()) })
    }
}

fn pending_media_task(node: &canvas::Node) -> Option<TaskId> {
    let data = node.data()?.as_object()?;
    let value = data.get("mediaTask")?;
    let entries = value
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![value.clone()]);
    for entry in entries {
        let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
        if matches!(status, "succeeded" | "failed" | "cancelled") {
            continue;
        }
        let id = entry
            .get("id")
            .or_else(|| entry.get("taskId"))
            .and_then(Value::as_str)?;
        if let Ok(task) = TaskId::parse(id) {
            return Some(task);
        }
    }
    None
}

fn approval_lock(provider: &str) -> Arc<Mutex<()>> {
    let map = APPROVAL_LOCKS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut map = map.lock().unwrap_or_else(|error| error.into_inner());
    Arc::clone(
        map.entry(provider.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

fn provider_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

fn extension_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "audio/mpeg" => "mp3",
        "audio/wav" => "wav",
        _ => "bin",
    }
}
