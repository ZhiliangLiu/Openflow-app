use std::collections::HashSet;
use std::sync::{Arc, Weak};

use agent::{
    AgentError, ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput, ToolProvider, ToolRequest, ToolScope,
};
use canvas::{
    CanvasCommand, CanvasQuery, CanvasQueryContext, EdgeId, NewConnection, NodeId, Point, Viewport,
};
use serde_json::{Map, Value, json};
use types::{CancellationToken, RunId};
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WriteMode, WriteOptions};

use crate::adapters::execution_host::{collect_canvas_paths, is_protected_write_path};
use crate::adapters::run_admission::RunRegistry;
use crate::adapters::semantic_tools::{SemanticToolRun, build_semantic_tools};
use crate::adapters::skill_tools::ReadSkillTool;
use crate::{AppHandle, CanvasId, PortFuture, Shared, StateMutex, app_error};

const MAX_READ_BYTES: usize = 256 * 1024;
const MAX_FIND_RESULTS: usize = 500;
const MAX_GREP_RESULTS: usize = 200;

pub(crate) struct AppCanvasAndWorkspaceToolProvider {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
}

impl AppCanvasAndWorkspaceToolProvider {
    pub(crate) fn new(handle: Weak<Shared>, runs: Arc<RunRegistry>) -> Self {
        Self { handle, runs }
    }
}

impl ToolProvider for AppCanvasAndWorkspaceToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(Vec::new());
            };
            let (project_id, workspace, default_canvas, semantic_epoch, default_canvas_path) = {
                let state = handle.state();
                let project = match &state.project {
                    Some(project) => project,
                    None => return Ok(Vec::new()),
                };
                let expected = format!("project-{}", project.id);
                if request.workspace.as_str() != expected {
                    return Ok(Vec::new());
                }
                let bound_canvas = self
                    .runs
                    .get(&request.run_id)
                    .and_then(|binding| binding.canvas);
                let default_canvas_path = bound_canvas.and_then(|canvas| {
                    project
                        .canvases
                        .get(&canvas)
                        .map(|slot| slot.path.as_str().to_owned())
                });
                let semantic_epoch = project
                    .semantic
                    .as_ref()
                    .map(|semantic| semantic.epoch().clone());
                (
                    project.id,
                    project.workspace.clone(),
                    bound_canvas,
                    semantic_epoch,
                    default_canvas_path,
                )
            };
            if let Some(epoch) = semantic_epoch {
                let read_only = request.scope == ToolScope::Temporary;
                let migration_source = self
                    .runs
                    .get(&request.run_id)
                    .and_then(|binding| binding.migration_source.clone());
                let run = Arc::new(SemanticToolRun::new(
                    Weak::clone(&self.handle),
                    project_id,
                    request.run_id,
                    epoch,
                    read_only,
                    default_canvas_path,
                    migration_source,
                ));
                let mut tools = build_semantic_tools(run);
                tools.push(Arc::new(ReadSkillTool::new(Weak::clone(&self.handle))));
                return Ok(tools);
            }
            let context = Arc::new(CanvasToolRun {
                handle: Weak::clone(&self.handle),
                project_id,
                run_id: request.run_id,
                workspace,
                default_canvas,
                read_only: request.scope == ToolScope::Temporary,
            });
            let mut tools: Vec<Arc<dyn Tool>> = vec![
                Arc::new(CanvasQueryTool::new(
                    Arc::clone(&context),
                    CanvasQueryOperation::Overview,
                )),
                Arc::new(CanvasQueryTool::new(
                    Arc::clone(&context),
                    CanvasQueryOperation::FindNodes,
                )),
                Arc::new(CanvasQueryTool::new(
                    Arc::clone(&context),
                    CanvasQueryOperation::Nodes,
                )),
                Arc::new(CanvasQueryTool::new(
                    Arc::clone(&context),
                    CanvasQueryOperation::Edges,
                )),
                Arc::new(WorkspaceReadTool::new(Arc::clone(&context))),
                Arc::new(WorkspaceListTool::new(Arc::clone(&context))),
                Arc::new(WorkspaceFindTool::new(Arc::clone(&context))),
                Arc::new(WorkspaceGrepTool::new(Arc::clone(&context))),
                Arc::new(ReadSkillTool::new(Weak::clone(&self.handle))),
            ];
            if !context.read_only {
                tools.extend([
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::AddNode,
                    )) as Arc<dyn Tool>,
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::UpdateNodeData,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::DeleteNodes,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::MoveNodes,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::RenameNodes,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::ConnectNodes,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::DeleteEdges,
                    )),
                    Arc::new(CanvasMutationTool::new(
                        Arc::clone(&context),
                        CanvasMutationOperation::SetViewport,
                    )),
                    Arc::new(WorkspaceWriteTool::new(Arc::clone(&context))),
                    Arc::new(WorkspaceEditTool::new(Arc::clone(&context))),
                ]);
            }
            Ok(tools)
        })
    }
}

struct CanvasToolRun {
    handle: Weak<Shared>,
    project_id: u64,
    run_id: RunId,
    workspace: Workspace,
    default_canvas: Option<CanvasId>,
    read_only: bool,
}

impl CanvasToolRun {
    fn app_handle(&self) -> Result<AppHandle, ToolError> {
        self.handle
            .upgrade()
            .map(AppHandle)
            .ok_or_else(|| ToolError::Failed("app.shutdown_in_progress".to_owned()))
    }

    fn verify_active(&self, context: &ToolContext, mutating: bool) -> Result<(), ToolError> {
        self.verify_active_parts(
            &context.cancel,
            &context.run_id,
            context.plan_active(),
            mutating,
        )
    }

    fn verify_active_parts(
        &self,
        cancel: &CancellationToken,
        run_id: &RunId,
        plan_active: bool,
        mutating: bool,
    ) -> Result<(), ToolError> {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if run_id != &self.run_id {
            return Err(ToolError::Denied("agent.run_changed".to_owned()));
        }
        if mutating && (self.read_only || plan_active) {
            return Err(ToolError::Denied("agent.plan_readonly".to_owned()));
        }
        let handle = self.app_handle()?;
        let state = handle.state();
        let current = state
            .project
            .as_ref()
            .map(|project| project.id)
            .ok_or_else(|| ToolError::Failed("app.no_project".to_owned()))?;
        if current != self.project_id {
            return Err(ToolError::Denied("app.project_changed".to_owned()));
        }
        Ok(())
    }

    fn resolve_canvas_id(&self, arguments: &Value) -> Result<CanvasId, ToolError> {
        let requested = arguments.get("canvasId").and_then(Value::as_str);
        let handle = self.app_handle()?;
        let state = handle.state();
        let project = state
            .project
            .as_ref()
            .filter(|project| project.id == self.project_id)
            .ok_or_else(|| ToolError::Denied("app.project_changed".to_owned()))?;
        if let Some(target) = requested {
            if let Ok(numeric) = target.parse::<u64>() {
                let id = CanvasId(numeric);
                if project.canvases.contains_key(&id) {
                    return Ok(id);
                }
            }
            if let Some((id, _)) = project
                .canvases
                .iter()
                .find(|(_, slot)| slot.path.as_str() == target)
            {
                return Ok(*id);
            }
            return Err(ToolError::InvalidArguments("canvasId".to_owned()));
        }
        if let Some(id) = self.default_canvas
            && project.canvases.contains_key(&id)
        {
            return Ok(id);
        }
        if project.canvases.len() == 1
            && let Some(id) = project.canvases.keys().next().copied()
        {
            return Ok(id);
        }
        Err(ToolError::Failed("app.not_found".to_owned()))
    }

    fn query_context(&self, canvas_id: CanvasId) -> Result<CanvasQueryContext, ToolError> {
        let handle = self.app_handle()?;
        let state = handle.state();
        let project = state
            .project
            .as_ref()
            .filter(|project| project.id == self.project_id)
            .ok_or_else(|| ToolError::Denied("app.project_changed".to_owned()))?;
        let slot = project
            .canvases
            .get(&canvas_id)
            .ok_or_else(|| ToolError::Failed("app.not_found".to_owned()))?;
        let canvases = project
            .canvases
            .values()
            .map(|entry| {
                let path = entry.path.as_str().to_owned();
                let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                (path, name)
            })
            .collect();
        Ok(CanvasQueryContext::new(slot.path.as_str().to_owned()).with_canvases(canvases))
    }

    async fn protected_canvases(
        &self,
        cancel: &CancellationToken,
    ) -> Result<HashSet<String>, ToolError> {
        let mut protected = collect_canvas_paths(&self.workspace, cancel)
            .await
            .map_err(ToolError::from)?;
        let open_paths: Vec<String> = {
            let handle = self.app_handle()?;
            let state = handle.state();
            state
                .project
                .as_ref()
                .filter(|project| project.id == self.project_id)
                .map(|project| {
                    project
                        .canvases
                        .values()
                        .map(|slot| slot.path.as_str().to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default()
        };
        for path in open_paths {
            protected.insert(path);
        }
        Ok(protected)
    }
}

#[derive(Clone, Copy)]
enum CanvasQueryOperation {
    Overview,
    FindNodes,
    Nodes,
    Edges,
}

struct CanvasQueryTool {
    run: Arc<CanvasToolRun>,
    operation: CanvasQueryOperation,
}

impl CanvasQueryTool {
    fn new(run: Arc<CanvasToolRun>, operation: CanvasQueryOperation) -> Self {
        Self { run, operation }
    }
}

impl Tool for CanvasQueryTool {
    fn definition(&self) -> ToolDefinition {
        let (name, description) = match self.operation {
            CanvasQueryOperation::Overview => {
                ("getCanvas", "Get canvas overview, counts, and metadata.")
            }
            CanvasQueryOperation::FindNodes => (
                "findCanvasNodes",
                "Find nodes on the canvas matching filters.",
            ),
            CanvasQueryOperation::Nodes => (
                "getCanvasNodes",
                "Get detailed data for specific canvas nodes.",
            ),
            CanvasQueryOperation::Edges => ("getCanvasEdges", "Get edges on the canvas."),
        };
        ToolDefinition::new(
            name,
            description,
            json!({
                "type": "object",
                "properties": {
                    "canvasId": { "type": "string" }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let canvas_id = self.run.resolve_canvas_id(&call.arguments)?;
            let query_context = self.run.query_context(canvas_id)?;
            let handle = self.run.app_handle()?;
            let slot = handle
                .canvas_slot(&canvas_id)
                .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
            let query = match self.operation {
                CanvasQueryOperation::Overview => CanvasQuery::Overview(call.arguments),
                CanvasQueryOperation::FindNodes => CanvasQuery::FindNodes(call.arguments),
                CanvasQueryOperation::Nodes => CanvasQuery::Nodes(call.arguments),
                CanvasQueryOperation::Edges => CanvasQuery::Edges(call.arguments),
            };
            let session = slot.session.lock().await;
            self.run.verify_active(&context, false)?;
            let value = session
                .query(&query, &query_context)
                .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
            Ok(ToolOutput::text(value.to_string()).with_details(value))
        })
    }
}

#[derive(Clone, Copy)]
enum CanvasMutationOperation {
    AddNode,
    UpdateNodeData,
    DeleteNodes,
    MoveNodes,
    RenameNodes,
    ConnectNodes,
    DeleteEdges,
    SetViewport,
}

struct CanvasMutationTool {
    run: Arc<CanvasToolRun>,
    operation: CanvasMutationOperation,
}

impl CanvasMutationTool {
    fn new(run: Arc<CanvasToolRun>, operation: CanvasMutationOperation) -> Self {
        Self { run, operation }
    }
}

impl Tool for CanvasMutationTool {
    fn definition(&self) -> ToolDefinition {
        let (name, description, parameters) = match self.operation {
            CanvasMutationOperation::AddNode => (
                "addCanvasNode",
                "Add a node to the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "nodeType": { "type": "string" },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "data": { "type": "object" },
                        "parent": { "type": "string" }
                    },
                    "required": ["nodeType"]
                }),
            ),
            CanvasMutationOperation::UpdateNodeData => (
                "updateCanvasNode",
                "Update data on an existing canvas node.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "data": { "type": "object" },
                        "set": { "type": "object" },
                        "remove": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["id"]
                }),
            ),
            CanvasMutationOperation::DeleteNodes => (
                "deleteCanvasNodes",
                "Delete one or more nodes from the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["ids"]
                }),
            ),
            CanvasMutationOperation::MoveNodes => (
                "moveCanvasNodes",
                "Move nodes to new positions on the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "moves": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "x": { "type": "number" },
                                    "y": { "type": "number" }
                                },
                                "required": ["id", "x", "y"]
                            }
                        }
                    },
                    "required": ["moves"]
                }),
            ),
            CanvasMutationOperation::RenameNodes => (
                "renameCanvasNodes",
                "Rename nodes on the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "renames": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "label": { "type": "string" }
                                },
                                "required": ["id", "label"]
                            }
                        }
                    },
                    "required": ["renames"]
                }),
            ),
            CanvasMutationOperation::ConnectNodes => (
                "connectCanvasNodes",
                "Connect nodes with edges on the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "connections": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "source": { "type": "string" },
                                    "sourceHandle": { "type": "string" },
                                    "target": { "type": "string" },
                                    "targetHandle": { "type": "string" }
                                },
                                "required": ["source", "sourceHandle", "target", "targetHandle"]
                            }
                        }
                    },
                    "required": ["connections"]
                }),
            ),
            CanvasMutationOperation::DeleteEdges => (
                "deleteCanvasEdges",
                "Delete edges from the canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["ids"]
                }),
            ),
            CanvasMutationOperation::SetViewport => (
                "setCanvasViewport",
                "Set the canvas viewport position and zoom.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "zoom": { "type": "number" }
                    },
                    "required": ["x", "y", "zoom"]
                }),
            ),
        };
        ToolDefinition::new(name, description, parameters)
            .with_access(ToolAccess::Mutating)
            .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            let canvas_id = self.run.resolve_canvas_id(&call.arguments)?;
            let command = parse_canvas_command(self.operation, &call.arguments)?;
            let handle = self.run.app_handle()?;
            let run = Arc::clone(&self.run);
            let cancel = context.cancel.clone();
            let run_id = context.run_id.clone();
            let plan_active = context.plan_active();
            let rejected = Arc::new(StateMutex::new(None));
            let rejected_for_check = Arc::clone(&rejected);
            let change = handle
                .apply_canvas_checked(&canvas_id, command, move || {
                    match run.verify_active_parts(&cancel, &run_id, plan_active, true) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            *rejected_for_check
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
                            Err(app_error("agent.tool_rejected"))
                        }
                    }
                })
                .await
                .map_err(|error| {
                    if let Some(tool_error) = rejected
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .take()
                    {
                        tool_error
                    } else {
                        ToolError::Failed(error.code().as_str().to_owned())
                    }
                })?;
            let details = json!({
                "added": change.added().iter().map(NodeId::as_str).collect::<Vec<_>>(),
                "removed": change.removed().iter().map(NodeId::as_str).collect::<Vec<_>>(),
                "changed": change.changed().iter().map(NodeId::as_str).collect::<Vec<_>>(),
                "edgesChanged": change.edges_changed(),
                "viewportChanged": change.viewport_changed(),
            });
            Ok(ToolOutput::text(details.to_string()).with_details(details))
        })
    }
}

fn parse_canvas_command(
    operation: CanvasMutationOperation,
    arguments: &Value,
) -> Result<CanvasCommand, ToolError> {
    match operation {
        CanvasMutationOperation::AddNode => {
            let id = match arguments.get("id").and_then(Value::as_str) {
                Some(text) => Some(
                    NodeId::parse(text)
                        .map_err(|_| ToolError::InvalidArguments("id".to_owned()))?,
                ),
                None => None,
            };
            let node_type = arguments
                .get("nodeType")
                .or_else(|| arguments.get("type"))
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("nodeType".to_owned()))?
                .to_owned();
            let x = arguments.get("x").and_then(Value::as_f64).unwrap_or(0.0);
            let y = arguments.get("y").and_then(Value::as_f64).unwrap_or(0.0);
            let position =
                Point::new(x, y).map_err(|_| ToolError::InvalidArguments("position".to_owned()))?;
            let data = arguments
                .get("data")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            let parent = match arguments.get("parent").and_then(Value::as_str) {
                Some(text) => Some(
                    NodeId::parse(text)
                        .map_err(|_| ToolError::InvalidArguments("parent".to_owned()))?,
                ),
                None => None,
            };
            Ok(CanvasCommand::AddNode {
                id,
                node_type,
                position,
                data,
                parent,
            })
        }
        CanvasMutationOperation::UpdateNodeData => {
            let id = required_node_id(arguments, "id")?;
            if let Some(set) = arguments.get("set").and_then(Value::as_object) {
                let remove = arguments
                    .get("remove")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(CanvasCommand::PatchNodeData {
                    id,
                    set: set.clone(),
                    remove,
                })
            } else {
                let data = arguments
                    .get("data")
                    .cloned()
                    .ok_or_else(|| ToolError::InvalidArguments("data".to_owned()))?;
                Ok(CanvasCommand::UpdateNodeData { id, data })
            }
        }
        CanvasMutationOperation::DeleteNodes => {
            let items = arguments
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
                ids.push(
                    NodeId::parse(text)
                        .map_err(|_| ToolError::InvalidArguments("ids".to_owned()))?,
                );
            }
            Ok(CanvasCommand::DeleteNodes { ids })
        }
        CanvasMutationOperation::MoveNodes => {
            let items = arguments
                .get("moves")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("moves".to_owned()))?;
            let mut moves = Vec::with_capacity(items.len());
            for item in items {
                let id = required_node_id(item, "id")?;
                let x = item
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| ToolError::InvalidArguments("x".to_owned()))?;
                let y = item
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| ToolError::InvalidArguments("y".to_owned()))?;
                let point = Point::new(x, y)
                    .map_err(|_| ToolError::InvalidArguments("moves".to_owned()))?;
                moves.push((id, point));
            }
            Ok(CanvasCommand::MoveNodes { moves })
        }
        CanvasMutationOperation::RenameNodes => {
            let items = arguments
                .get("renames")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("renames".to_owned()))?;
            let mut renames = Vec::with_capacity(items.len());
            for item in items {
                let id = required_node_id(item, "id")?;
                let label = item
                    .get("label")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::InvalidArguments("label".to_owned()))?
                    .to_owned();
                renames.push((id, label));
            }
            Ok(CanvasCommand::RenameNodes { renames })
        }
        CanvasMutationOperation::ConnectNodes => {
            let items = arguments
                .get("connections")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("connections".to_owned()))?;
            let mut connections = Vec::with_capacity(items.len());
            for item in items {
                let source = required_node_id(item, "source")?;
                let target = required_node_id(item, "target")?;
                let source_handle = item
                    .get("sourceHandle")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::InvalidArguments("sourceHandle".to_owned()))?
                    .to_owned();
                let target_handle = item
                    .get("targetHandle")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::InvalidArguments("targetHandle".to_owned()))?
                    .to_owned();
                let connection =
                    NewConnection::new(source, source_handle, target, target_handle)
                        .map_err(|_| ToolError::InvalidArguments("connections".to_owned()))?;
                connections.push(connection);
            }
            Ok(CanvasCommand::Connect { connections })
        }
        CanvasMutationOperation::DeleteEdges => {
            let items = arguments
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
                ids.push(
                    EdgeId::parse(text)
                        .map_err(|_| ToolError::InvalidArguments("ids".to_owned()))?,
                );
            }
            Ok(CanvasCommand::DeleteEdges { ids })
        }
        CanvasMutationOperation::SetViewport => {
            let x = arguments
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::InvalidArguments("x".to_owned()))?;
            let y = arguments
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::InvalidArguments("y".to_owned()))?;
            let zoom = arguments
                .get("zoom")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::InvalidArguments("zoom".to_owned()))?;
            let viewport = Viewport::new(x, y, zoom)
                .map_err(|_| ToolError::InvalidArguments("viewport".to_owned()))?;
            Ok(CanvasCommand::SetViewport { viewport })
        }
    }
}

fn required_node_id(arguments: &Value, field: &str) -> Result<NodeId, ToolError> {
    let text = arguments
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArguments(field.to_owned()))?;
    NodeId::parse(text).map_err(|_| ToolError::InvalidArguments(field.to_owned()))
}

struct WorkspaceReadTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceReadTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceReadTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "read",
            "Read a text file from the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer", "minimum": 1 },
                    "limit": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let path_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("path".to_owned()))?;
            let path = WorkspacePath::parse(path_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let content = self
                .run
                .workspace
                .read_limited(&path, MAX_READ_BYTES as u64, &context.cancel)
                .await
                .map_err(|error| match error {
                    WorkspaceError::FileTooLarge => {
                        ToolError::Failed("app.file_too_large".to_owned())
                    }
                    other => workspace_tool_error(other),
                })?;
            let (bytes, _) = content.into_parts();
            let text = String::from_utf8(bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            let offset = call
                .arguments
                .get("offset")
                .and_then(Value::as_u64)
                .map(|value| value.saturating_sub(1) as usize)
                .unwrap_or(0);
            let limit = call
                .arguments
                .get("limit")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let lines: Vec<&str> = text.lines().collect();
            let slice = if offset >= lines.len() {
                String::new()
            } else {
                let end = limit
                    .map(|count| offset.saturating_add(count).min(lines.len()))
                    .unwrap_or(lines.len());
                lines[offset..end].join("\n")
            };
            Ok(ToolOutput::text(slice))
        })
    }
}

struct WorkspaceListTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceListTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceListTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "ls",
            "List entries in a workspace directory.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let path_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            let path = WorkspacePath::parse(path_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let entries = self
                .run
                .workspace
                .list(&path)
                .await
                .map_err(workspace_tool_error)?;
            let mut lines = Vec::with_capacity(entries.len());
            for entry in entries {
                let suffix = if entry.entry_type() == EntryType::Directory {
                    "/"
                } else {
                    ""
                };
                lines.push(format!("{}{suffix}", entry.path().as_str()));
            }
            lines.sort();
            Ok(ToolOutput::text(lines.join("\n")))
        })
    }
}

struct WorkspaceFindTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceFindTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceFindTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "find",
            "Find files in the workspace matching a pattern.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "pattern": { "type": "string" }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let root_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            let pattern = call
                .arguments
                .get("pattern")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let root = WorkspacePath::parse(root_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let mut queue = vec![root];
            let mut matches = Vec::new();
            while let Some(directory) = queue.pop() {
                if context.cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let entries = match self.run.workspace.list(&directory).await {
                    Ok(entries) => entries,
                    Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                    Err(error) => return Err(workspace_tool_error(error)),
                };
                for entry in entries {
                    let relative = entry.path().as_str();
                    if relative
                        .split('/')
                        .any(|segment| segment.eq_ignore_ascii_case(".agent"))
                    {
                        continue;
                    }
                    if entry.entry_type() == EntryType::Directory {
                        queue.push(entry.path().clone());
                    } else if pattern.is_empty() || relative.to_ascii_lowercase().contains(&pattern)
                    {
                        matches.push(relative.to_owned());
                        if matches.len() >= MAX_FIND_RESULTS {
                            break;
                        }
                    }
                }
                if matches.len() >= MAX_FIND_RESULTS {
                    break;
                }
            }
            matches.sort();
            Ok(ToolOutput::text(matches.join("\n")))
        })
    }
}

struct WorkspaceGrepTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceGrepTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceGrepTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "grep",
            "Search text files in the workspace for a substring.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "ignoreCase": { "type": "boolean" }
                },
                "required": ["pattern"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let pattern = call
                .arguments
                .get("pattern")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("pattern".to_owned()))?;
            let ignore_case = call
                .arguments
                .get("ignoreCase")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let needle = if ignore_case {
                pattern.to_ascii_lowercase()
            } else {
                pattern.to_owned()
            };
            let root_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            let root = WorkspacePath::parse(root_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let mut queue = vec![root];
            let mut hits = Vec::new();
            while let Some(directory) = queue.pop() {
                if context.cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let entries = match self.run.workspace.list(&directory).await {
                    Ok(entries) => entries,
                    Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                    Err(error) => return Err(workspace_tool_error(error)),
                };
                for entry in entries {
                    let relative = entry.path().as_str();
                    if relative
                        .split('/')
                        .any(|segment| segment.eq_ignore_ascii_case(".agent"))
                    {
                        continue;
                    }
                    if entry.entry_type() == EntryType::Directory {
                        queue.push(entry.path().clone());
                        continue;
                    }
                    if entry.entry_type() != EntryType::File {
                        continue;
                    }
                    let content = match self
                        .run
                        .workspace
                        .read_limited(entry.path(), MAX_READ_BYTES as u64, &context.cancel)
                        .await
                    {
                        Ok(content) => content,
                        Err(WorkspaceError::Cancelled) => return Err(ToolError::Cancelled),
                        Err(_) => continue,
                    };
                    let (bytes, _) = content.into_parts();
                    let Ok(text) = String::from_utf8(bytes) else {
                        continue;
                    };
                    for (index, line) in text.lines().enumerate() {
                        let matched = if ignore_case {
                            line.to_ascii_lowercase().contains(&needle)
                        } else {
                            line.contains(&needle)
                        };
                        if matched {
                            hits.push(format!("{relative}:{}:{line}", index + 1));
                            if hits.len() >= MAX_GREP_RESULTS {
                                break;
                            }
                        }
                    }
                    if hits.len() >= MAX_GREP_RESULTS {
                        break;
                    }
                }
                if hits.len() >= MAX_GREP_RESULTS {
                    break;
                }
            }
            Ok(ToolOutput::text(hits.join("\n")))
        })
    }
}

struct WorkspaceWriteTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceWriteTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceWriteTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "write",
            "Write a text file in the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            let path_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("path".to_owned()))?;
            let content = call
                .arguments
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?;
            let path = WorkspacePath::parse(path_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let protected = self.run.protected_canvases(&context.cancel).await?;
            if is_protected_write_path(path.as_str(), &protected) {
                return Err(ToolError::Denied("protected_path".to_owned()));
            }
            if let Some(parent) = path.parent()
                && !parent.as_str().is_empty()
            {
                self.run
                    .workspace
                    .create_directory(&parent)
                    .await
                    .map_err(workspace_tool_error)?;
            }
            self.run.verify_active(&context, true)?;
            match self.run.workspace.read(&path, &context.cancel).await {
                Ok(existing) => {
                    let entry_key = existing.entry_key().clone();
                    let (_, revision) = existing.into_parts();
                    self.run
                        .workspace
                        .write_with_options(
                            &path,
                            content.as_bytes(),
                            WriteMode::Overwrite {
                                expected: Some(revision),
                            },
                            WriteOptions::default().with_expected_entry(entry_key),
                        )
                        .await
                        .map_err(workspace_tool_error)?;
                }
                Err(WorkspaceError::NotFound) => {
                    self.run
                        .workspace
                        .write(&path, content.as_bytes(), WriteMode::CreateNew)
                        .await
                        .map_err(workspace_tool_error)?;
                }
                Err(error) => return Err(workspace_tool_error(error)),
            }
            Ok(ToolOutput::text(format!("wrote {}", path.as_str())))
        })
    }
}

struct WorkspaceEditTool {
    run: Arc<CanvasToolRun>,
}

impl WorkspaceEditTool {
    fn new(run: Arc<CanvasToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for WorkspaceEditTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "edit",
            "Replace exact text inside a workspace file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "oldText": { "type": "string" },
                    "newText": { "type": "string" }
                },
                "required": ["path", "oldText", "newText"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            let path_text = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("path".to_owned()))?;
            let old_text = call
                .arguments
                .get("oldText")
                .or_else(|| call.arguments.get("old_text"))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("oldText".to_owned()))?;
            let new_text = call
                .arguments
                .get("newText")
                .or_else(|| call.arguments.get("new_text"))
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("newText".to_owned()))?;
            let path = WorkspacePath::parse(path_text)
                .map_err(|_| ToolError::InvalidArguments("path".to_owned()))?;
            let protected = self.run.protected_canvases(&context.cancel).await?;
            if is_protected_write_path(path.as_str(), &protected) {
                return Err(ToolError::Denied("protected_path".to_owned()));
            }
            let existing = self
                .run
                .workspace
                .read(&path, &context.cancel)
                .await
                .map_err(workspace_tool_error)?;
            let entry_key = existing.entry_key().clone();
            let (bytes, revision) = existing.into_parts();
            let text = String::from_utf8(bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            if !text.contains(old_text) {
                return Err(ToolError::Failed("app.edit_target_not_found".to_owned()));
            }
            let updated = text.replacen(old_text, new_text, 1);
            self.run.verify_active(&context, true)?;
            self.run
                .workspace
                .write_checked(
                    &path,
                    updated.as_bytes(),
                    WriteMode::Overwrite {
                        expected: Some(revision),
                    },
                    &entry_key,
                )
                .await
                .map_err(workspace_tool_error)?;
            Ok(ToolOutput::text(format!("edited {}", path.as_str())))
        })
    }
}

fn workspace_tool_error(error: WorkspaceError) -> ToolError {
    match error {
        WorkspaceError::Cancelled => ToolError::Cancelled,
        other => ToolError::Failed(other.code().as_str().to_owned()),
    }
}
