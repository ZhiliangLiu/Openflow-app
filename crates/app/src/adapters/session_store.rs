use crate::*;

impl AppHandle {
    pub async fn open_agent_session(
        &self,
        _file: Option<SessionFile>,
    ) -> Result<SessionHandle, AppError> {
        Err(unavailable())
    }

    pub async fn subscribe_agent_session(
        &self,
        _session: &SessionHandle,
    ) -> Result<(SessionSnapshot, EventStream), AppError> {
        Err(unavailable())
    }

    pub async fn send_agent_message(
        &self,
        _request: AgentMessage,
    ) -> Result<TaskHandle<AgentOutput>, AppError> {
        Err(unavailable())
    }

    pub async fn apply_agent_command(
        &self,
        _session: &SessionHandle,
        _command: AgentCommand,
    ) -> Result<AgentCommandResult, AppError> {
        Err(unavailable())
    }
}
