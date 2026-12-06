use crate::*;

impl AppHandle {
    pub async fn connector_settings(&self) -> Result<ConnectorSettingsSnapshot, AppError> {
        Err(unavailable())
    }

    pub async fn apply_connector_settings(
        &self,
        _expected: ConnectorSettingsRevision,
        _change: ConnectorSettingsChange,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        Err(unavailable())
    }

    pub fn start_connector_operation(
        &self,
        _operation: ConnectorOperation,
    ) -> Result<TaskHandle<ConnectorOperationResult>, AppError> {
        Err(unavailable())
    }

    pub fn connector_operation_result(
        &self,
        _task: &TaskId,
    ) -> Result<Option<ConnectorOperationResult>, AppError> {
        Err(unavailable())
    }
}
