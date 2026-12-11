use std::sync::{Arc, Weak};

use agent::{AgentError, Tool, ToolProvider, ToolRequest, ToolScope};
use types::CancellationToken;

use crate::adapters::run_admission::RunRegistry;
use crate::adapters::semantic_tools::{SemanticToolRun, build_semantic_tools};
use crate::{AppHandle, PortFuture, Shared};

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
            let Some((project_id, default_canvas_path)) = ({
                let state = handle.state();
                let Some(project) = &state.project else {
                    return Ok(Vec::new());
                };
                let expected = format!("project-{}", project.id);
                if request.workspace.as_str() != expected {
                    return Ok(Vec::new());
                }
                drop(project);
                let default_canvas_path = handle
                    .local_project_state()
                    .ok()
                    .and_then(|state| state.last_canvas().map(str::to_owned));
                Some((project.id, default_canvas_path))
            }) else {
                return Ok(Vec::new());
            };
            let Some(epoch) = handle
                .semantic_project()
                .ok()
                .map(|semantic| semantic.epoch().clone())
            else {
                return Ok(Vec::new());
            };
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
            Ok(build_semantic_tools(run))
        })
    }
}
