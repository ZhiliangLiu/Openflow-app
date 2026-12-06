use crate::*;

impl AppHandle {
    pub fn generate(
        &self,
        _request: GenerationRequest,
    ) -> Result<TaskHandle<GenerationOutput>, AppError> {
        Err(unavailable())
    }

    pub fn resume_generation(
        &self,
        _task: &TaskId,
    ) -> Result<TaskHandle<GenerationOutput>, AppError> {
        Err(unavailable())
    }
}
