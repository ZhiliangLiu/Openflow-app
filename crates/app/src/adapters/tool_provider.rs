use std::collections::HashSet;
use std::sync::Arc;

use agent::{AgentError, Tool, ToolProvider, ToolRequest};
use types::CancellationToken;

use crate::PortFuture;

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
