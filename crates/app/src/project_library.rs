use std::path::Path;

use crate::*;

impl AppHandle {
    pub async fn create_project(&self, _request: NewProject) -> Result<ProjectSummary, AppError> {
        Err(unavailable())
    }

    pub async fn relocate_project(
        &self,
        _previous: &Path,
        _location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        Err(unavailable())
    }

    pub async fn forget_project(&self, _directory: &Path) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn close_project_discarding_unsaved(&self) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub fn take_pending_agent_message(&self) -> Option<PendingAgentMessage> {
        None
    }

    pub async fn check_project_directory(
        &self,
        _directory: &Path,
    ) -> Result<ProjectDirectoryStatus, AppError> {
        Err(unavailable())
    }
}
