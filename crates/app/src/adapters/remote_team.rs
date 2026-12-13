use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use agent::{AgentError, RemoteTeamPort, RemoteTeamReply, RemoteTeamRequest};
use connectors::{
    A2aClient, A2aContinuation, A2aEndpoint, A2aEvent, A2aOutcome, A2aResultPart, A2aRunInput,
    A2aStatus, A2aTeamRecord, RequestContext,
};
use serde_json::Value;
use types::CancellationToken;

use crate::*;

const REMOTE_TEAM_TIMEOUT: Duration = Duration::from_secs(300);

pub struct ConnectorRemoteTeams {
    handle: AppHandle,
}

impl ConnectorRemoteTeams {
    pub fn new(handle: AppHandle) -> Self {
        Self { handle }
    }
}

impl RemoteTeamPort for ConnectorRemoteTeams {
    fn send<'a>(
        &'a self,
        request: RemoteTeamRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<RemoteTeamReply, AgentError>> + Send + 'a>> {
        Box::pin(async move {
            self.handle
                .remote_team_send(request, cancel)
                .await
                .map_err(to_agent_error)
        })
    }
}

impl AppHandle {
    pub fn remote_team_port(&self) -> ConnectorRemoteTeams {
        ConnectorRemoteTeams::new(self.clone())
    }

    pub async fn remote_team_send(
        &self,
        request: RemoteTeamRequest,
        cancel: CancellationToken,
    ) -> Result<RemoteTeamReply, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.remote_team_send_inner(request, cancel).await })
            .await
    }

    async fn remote_team_send_inner(
        &self,
        request: RemoteTeamRequest,
        cancel: CancellationToken,
    ) -> Result<RemoteTeamReply, AppError> {
        let (value, revision) = self.connector_settings_value()?;
        let record = record_for(&value, &request.team)?;
        if !record.enabled() {
            return Err(app_error("connectors.a2a_team_disabled"));
        }
        let endpoint = endpoint_for(self, &record)?;
        let client = A2aClient::new().map_err(AppError::from)?;
        let context = request_context(&cancel);
        let connection = client
            .connect(&endpoint, context)
            .await
            .map_err(AppError::from)?;
        let (current, current_revision) = self.connector_settings_value()?;
        if current_revision != revision {
            return Err(app_error("connectors.conflict"));
        }
        let current_record = record_for(&current, &request.team)?;
        if !current_record.enabled() {
            return Err(app_error("connectors.a2a_team_disabled"));
        }
        let input = run_input(&request)?;
        let mut run = connection
            .run(input, request_context(&cancel))
            .map_err(AppError::from)?;
        let mut continuation: Option<A2aContinuation> = None;
        loop {
            let event = tokio::select! {
                _ = cancel.cancelled() => return Err(app_error("connectors.cancelled")),
                event = run.next() => event,
            };
            let Some(event) = event else {
                return Err(app_error("connectors.a2a_result_unknown"));
            };
            match event {
                A2aEvent::Identified(identified) => continuation = Some(identified),
                A2aEvent::Progress(_) => {}
                A2aEvent::Finished(outcome) => {
                    return finish_reply(outcome, continuation, &request);
                }
                _ => {}
            }
        }
    }
}

fn request_context(cancel: &CancellationToken) -> RequestContext {
    RequestContext::new(Instant::now() + REMOTE_TEAM_TIMEOUT, cancel.clone())
}

pub(crate) fn record_for(value: &Value, team: &str) -> Result<A2aTeamRecord, AppError> {
    let Some(teams) = value
        .pointer("/a2a/remote_teams")
        .and_then(Value::as_object)
    else {
        return Err(app_error("connectors.a2a_team_disabled"));
    };
    let Some(record) = teams.get(team) else {
        return Err(app_error("connectors.a2a_team_disabled"));
    };
    serde_json::from_value(record.clone()).map_err(|_| app_error("connectors.a2a_team_disabled"))
}

pub(crate) fn endpoint_for(
    handle: &AppHandle,
    record: &A2aTeamRecord,
) -> Result<A2aEndpoint, AppError> {
    let mut endpoint = A2aEndpoint::new(record.card_url()).map_err(AppError::from)?;
    if let Some(origin) = record.approved_service_origin() {
        endpoint = endpoint
            .with_approved_service_origin(origin)
            .map_err(AppError::from)?;
    }
    if let Some(token) = record.token() {
        let resolved = handle.resolve_connector_secret(token)?;
        endpoint = endpoint.with_token(resolved).map_err(AppError::from)?;
    }
    Ok(endpoint)
}

fn run_input(request: &RemoteTeamRequest) -> Result<A2aRunInput, AppError> {
    let mut input = A2aRunInput::new(&request.message).map_err(AppError::from)?;
    if request.task_id.is_some() || request.context_id.is_some() {
        let continuation =
            A2aContinuation::new(request.task_id.as_deref(), request.context_id.as_deref())
                .map_err(AppError::from)?;
        input = input.with_continuation(continuation);
    }
    Ok(input)
}

fn finish_reply(
    outcome: A2aOutcome,
    continuation: Option<A2aContinuation>,
    request: &RemoteTeamRequest,
) -> Result<RemoteTeamReply, AppError> {
    let last = outcome.continuation().cloned().or(continuation);
    let text = parts_text(outcome.parts());
    match outcome.status() {
        A2aStatus::Completed | A2aStatus::Limited => {
            Ok(RemoteTeamReply::Completed { text, usage: None })
        }
        A2aStatus::InputRequired => {
            let task_id = last
                .as_ref()
                .and_then(A2aContinuation::task_id)
                .map(str::to_owned)
                .or_else(|| request.task_id.clone())
                .ok_or_else(|| app_error("connectors.a2a_remote_failed"))?;
            let context_id = last
                .as_ref()
                .and_then(A2aContinuation::context_id)
                .map(str::to_owned)
                .or_else(|| request.context_id.clone());
            Ok(RemoteTeamReply::InputRequired {
                task_id,
                context_id,
                question: text,
            })
        }
        A2aStatus::Failed | A2aStatus::AuthRequired => Ok(RemoteTeamReply::Failed {
            code: outcome
                .error()
                .map(|error| error.code().as_str().to_owned())
                .unwrap_or_else(|| "connectors.a2a_remote_failed".to_owned()),
        }),
        A2aStatus::Cancelled => Err(app_error("connectors.cancelled")),
        A2aStatus::ResultUnknown => Err(app_error("connectors.a2a_result_unknown")),
        _ => Err(app_error("connectors.a2a_remote_failed")),
    }
}

fn parts_text(parts: &[A2aResultPart]) -> String {
    let mut lines = Vec::new();
    for part in parts {
        match part {
            A2aResultPart::Text(text) => lines.push(text.clone()),
            A2aResultPart::RemoteUrl { filename, url } => {
                lines.push(match filename {
                    Some(name) => format!("[{name}]({url})"),
                    None => url.clone(),
                });
            }
            A2aResultPart::RemoteAttachment { filename, bytes } => lines.push(match filename {
                Some(name) => format!("{name} ({bytes} bytes)"),
                None => format!("attachment ({bytes} bytes)"),
            }),
            _ => {}
        }
    }
    lines.join("\n")
}

fn to_agent_error(error: AppError) -> AgentError {
    match error.code().as_str() {
        "connectors.cancelled" | "agent.cancelled" => AgentError::Cancelled,
        "connectors.a2a_result_unknown" | "connectors.mcp_result_unknown" => {
            AgentError::ToolResultUnknown(error.code().as_str().to_owned())
        }
        _ => AgentError::ToolFailed,
    }
}
