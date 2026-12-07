use std::collections::HashSet;
use std::sync::Arc;

use agent::{AgentError, SessionFile, Tool, ToolProvider, ToolRequest, ToolScope, WorkspaceId};
use types::CancellationToken;

use crate::PortFuture;

#[derive(Clone, Debug)]
pub(crate) struct ToolGrant {
    scopes: Vec<ToolScope>,
    workspaces: Vec<WorkspaceId>,
    sessions: Vec<SessionFile>,
    team_member: Option<String>,
}

impl ToolGrant {
    pub(crate) fn new(scopes: Vec<ToolScope>) -> Self {
        Self {
            scopes,
            workspaces: Vec::new(),
            sessions: Vec::new(),
            team_member: None,
        }
    }

    pub(crate) fn all() -> Self {
        Self::new(vec![
            ToolScope::Main,
            ToolScope::Child,
            ToolScope::Scheduled,
            ToolScope::Temporary,
        ])
    }

    pub(crate) fn with_workspace(mut self, workspace: WorkspaceId) -> Self {
        self.workspaces.push(workspace);
        self
    }

    pub(crate) fn with_session(mut self, session: SessionFile) -> Self {
        self.sessions.push(session);
        self
    }

    pub(crate) fn with_team_member(mut self, member: impl Into<String>) -> Self {
        self.team_member = Some(member.into());
        self
    }

    fn allows(&self, request: &ToolRequest) -> bool {
        if !self.scopes.contains(&request.scope) {
            return false;
        }
        if !self.workspaces.is_empty() && !self.workspaces.contains(&request.workspace) {
            return false;
        }
        if !self.sessions.is_empty()
            && !request
                .session
                .as_ref()
                .is_some_and(|session| self.sessions.contains(session))
        {
            return false;
        }
        if let Some(member) = &self.team_member
            && request.team_member.as_ref() != Some(member)
        {
            return false;
        }
        true
    }
}

struct AuthorizedTool {
    tool: Arc<dyn Tool>,
    grant: ToolGrant,
}

#[derive(Default)]
pub(crate) struct RunToolProvider {
    tools: Vec<AuthorizedTool>,
}

impl RunToolProvider {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn register(
        &mut self,
        tool: Arc<dyn Tool>,
        grant: ToolGrant,
    ) -> Result<(), AgentError> {
        let name = tool.definition().name;
        if self
            .tools
            .iter()
            .any(|existing| existing.tool.definition().name == name)
        {
            return Err(AgentError::ToolDuplicate(name));
        }
        self.tools.push(AuthorizedTool { tool, grant });
        Ok(())
    }
}

impl ToolProvider for RunToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let mut tools = Vec::new();
            let mut names = HashSet::new();
            for entry in &self.tools {
                if !entry.grant.allows(&request) {
                    continue;
                }
                let name = entry.tool.definition().name;
                if !names.insert(name.clone()) {
                    return Err(AgentError::ToolDuplicate(name));
                }
                tools.push(Arc::clone(&entry.tool));
            }
            Ok(tools)
        })
    }
}

pub(crate) struct AppToolProvider {
    providers: Vec<Arc<dyn ToolProvider>>,
}

impl AppToolProvider {
    pub(crate) fn new(providers: Vec<Arc<dyn ToolProvider>>) -> Self {
        Self { providers }
    }
}

impl ToolProvider for AppToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let mut combined = Vec::new();
            let mut names = HashSet::new();
            for provider in &self.providers {
                let batch = provider.tools(request.clone(), cancel.clone()).await?;
                for tool in batch {
                    let name = tool.definition().name;
                    if !names.insert(name.clone()) {
                        return Err(AgentError::ToolDuplicate(name));
                    }
                    combined.push(tool);
                }
            }
            Ok(combined)
        })
    }
}
