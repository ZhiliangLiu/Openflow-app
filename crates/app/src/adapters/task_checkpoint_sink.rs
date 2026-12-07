use std::sync::Arc;

use providers::{MediaCheckpoint, ProviderError, TaskCheckpointSink};
use types::TaskId;
use workspace::Workspace;

use crate::PortFuture;
use crate::media_generation::MediaCoordinator;

pub(crate) struct MediaTaskCheckpointSink {
    coordinator: Arc<MediaCoordinator>,
    data_workspace: Workspace,
    project_id: u64,
}

impl MediaTaskCheckpointSink {
    pub(crate) fn new(
        coordinator: Arc<MediaCoordinator>,
        data_workspace: Workspace,
        project_id: u64,
    ) -> Self {
        Self {
            coordinator,
            data_workspace,
            project_id,
        }
    }
}

impl TaskCheckpointSink for MediaTaskCheckpointSink {
    fn save<'a>(
        &'a self,
        task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> PortFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            self.coordinator
                .persist_checkpoint(&self.data_workspace, self.project_id, task_id, checkpoint)
                .await
        })
    }
}
