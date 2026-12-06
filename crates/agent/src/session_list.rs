use crate::contracts::{AgentError, SessionSummary, WorkspaceId};
use crate::runtime::{RuntimeInner, SessionKey, summary_name};
use crate::session::SessionDocument;

pub(crate) async fn list(
    inner: &RuntimeInner,
    workspace: &WorkspaceId,
) -> Result<Vec<SessionSummary>, AgentError> {
    let listings = inner.dependencies.sessions.list(workspace.clone()).await?;
    let mut summaries = Vec::new();
    for listing in listings {
        let file = listing.file;
        let stored = match inner
            .dependencies
            .sessions
            .load(workspace.clone(), file.clone())
            .await
        {
            Ok(stored) => stored,
            Err(_) => {
                summaries.push(crate::contracts::SessionSummary {
                    file: file.clone(),
                    session_id: types::SessionId::parse(file.as_str().trim_end_matches(".jsonl"))
                        .map_err(|_| AgentError::SessionInvalid)?,
                    name: None,
                    modified_ms: 0,
                    message_count: 0,
                    readonly: true,
                    parent_file: None,
                    running: false,
                    run_id: None,
                });
                continue;
            }
        };
        let document = SessionDocument::parse(&stored.bytes)?;
        if document.parent_session().is_some() {
            continue;
        }
        let session_id = types::SessionId::parse(&document.header_id())
            .map_err(|_| AgentError::SessionInvalid)?;
        let key = SessionKey::from_parts(workspace, &file);
        let (running, run_id) = inner
            .sessions
            .lock()
            .expect("agent sessions lock")
            .get(&key)
            .map(|state| (state.is_running(), state.active_run_id()))
            .unwrap_or((false, None));
        summaries.push(crate::contracts::SessionSummary {
            file,
            session_id,
            name: summary_name(&document),
            modified_ms: document.modified_ms(),
            message_count: document.message_count(),
            readonly: document.readonly(),
            parent_file: None,
            running,
            run_id,
        });
    }
    summaries.sort_by_key(|summary| std::cmp::Reverse(summary.modified_ms));
    Ok(summaries)
}
