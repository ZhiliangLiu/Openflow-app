use crate::*;

impl AppHandle {
    pub fn clone_project(
        &self,
        _request: CloneProjectRequest,
    ) -> Result<TaskHandle<ProjectSummary>, AppError> {
        Err(unavailable())
    }

    pub fn export_project(
        &self,
        _target: SaveTarget,
    ) -> Result<TaskHandle<ProjectExport>, AppError> {
        Err(unavailable())
    }

    pub async fn list_project_entries(
        &self,
        _path: &WorkspacePath,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        Err(unavailable())
    }

    pub async fn read_project_file(&self, _path: &WorkspacePath) -> Result<Vec<u8>, AppError> {
        Err(unavailable())
    }

    pub async fn rename_project_entry(
        &self,
        _from: &WorkspacePath,
        _to: &WorkspacePath,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn copy_project_entry(
        &self,
        _source: &WorkspacePath,
        _target: &WorkspacePath,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn create_project_directory(&self, _path: &WorkspacePath) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn project_file_source(
        &self,
        _path: &WorkspacePath,
    ) -> Result<ProjectFileSource, AppError> {
        Err(unavailable())
    }

    pub async fn reveal_project_entry(&self, _path: &WorkspacePath) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn import_chat_image(&self, _url: &str) -> Result<ImportedImage, AppError> {
        Err(unavailable())
    }

    pub async fn save_project_file_as(
        &self,
        _path: &WorkspacePath,
        _target: SaveTarget,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn open_url(&self, _url: &str) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn delete_project_entry(
        &self,
        _path: &WorkspacePath,
        _recursive: bool,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn copy_canvas_nodes(
        &self,
        _canvas: &CanvasId,
        _selection: &[NodeId],
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn paste_canvas_nodes(
        &self,
        _canvas: &CanvasId,
        _token: &str,
        _position: Point,
    ) -> Result<CanvasChange, AppError> {
        Err(unavailable())
    }
}
