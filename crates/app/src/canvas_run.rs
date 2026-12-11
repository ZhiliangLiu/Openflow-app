use std::collections::HashMap;

use crate::*;

pub(crate) use crate::semantic_run::QuoteCache;

pub(crate) type NodeRunStates = HashMap<(CanvasId, NodeId), NodeRunState>;

impl AppHandle {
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

    pub(crate) fn cancel_for_canvas(&self, _canvas: CanvasId) {}

    pub(crate) fn cancel_all_for_project(&self, project_id: u64) {
        self.cancel_project_tasks(project_id);
    }

    pub(crate) async fn resume_pending_node_tasks(&self, _canvas: CanvasId) {
        tokio::task::yield_now().await;
    }
}
