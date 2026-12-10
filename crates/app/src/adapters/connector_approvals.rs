use crate::*;
use connectors::McpTransport;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, Weak};
use uuid::Uuid;

use super::connector_settings::{
    CONNECTORS_KEY, approval_subject, grant_now_ms, grant_scope_name,
    requires_non_loopback_approval, server_available, server_digest, server_record, upsert_grant,
};

#[derive(Clone)]
struct ApprovalEntry {
    owner: Weak<Shared>,
    approval: PendingApproval,
    subject: String,
    superseded: bool,
    in_progress: bool,
    project: Option<PathBuf>,
}

static APPROVALS: OnceLock<Mutex<HashMap<ApprovalId, ApprovalEntry>>> = OnceLock::new();

fn approvals() -> &'static Mutex<HashMap<ApprovalId, ApprovalEntry>> {
    APPROVALS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn conflict() -> AppError {
    app_error("app.conflict")
}

fn current_project(handle: &AppHandle) -> (Option<ProjectSummary>, Option<PathBuf>) {
    let state = handle.state();
    let summary = state
        .project
        .as_ref()
        .map(|project| project.summary.clone());
    let directory = summary
        .as_ref()
        .map(|summary| summary.directory().to_path_buf());
    (summary, directory)
}

impl AppHandle {
    pub(crate) fn register_connector_approval(
        &self,
        request: ApprovalRequest,
        subject: String,
    ) -> Result<(), AppError> {
        let owner = Arc::downgrade(&self.0);
        let (summary, project) = current_project(self);
        let id = ApprovalId::from_host(Uuid::new_v4().to_string());
        let approval = PendingApproval {
            id: id.clone(),
            project: summary,
            task: None,
            session: None,
            request,
        };
        {
            let mut registry = approvals()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            registry.retain(|_, entry| entry.owner.strong_count() > 0);
            for entry in registry.values_mut() {
                if Weak::ptr_eq(&entry.owner, &owner) && entry.subject == subject {
                    entry.superseded = true;
                }
            }
            registry.insert(
                id.clone(),
                ApprovalEntry {
                    owner,
                    approval,
                    subject,
                    superseded: false,
                    in_progress: false,
                    project,
                },
            );
        }
        self.state().emit(AppEvent::ApprovalChanged { id });
        Ok(())
    }

    pub(crate) fn has_active_connector_approval(&self, subject: &str) -> bool {
        let owner = Arc::downgrade(&self.0);
        let (_, project) = current_project(self);
        approvals()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .any(|entry| {
                Weak::ptr_eq(&entry.owner, &owner)
                    && entry.subject == subject
                    && !entry.superseded
                    && entry.project == project
            })
    }

    pub(crate) fn refresh_connector_approvals(&self) {
        let current = self.connector_settings_value();
        let owner = Arc::downgrade(&self.0);
        let (_, project) = current_project(self);
        let changed = {
            let mut registry = approvals()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            registry.retain(|_, entry| entry.owner.strong_count() > 0);
            let mut changed = Vec::new();
            for (id, entry) in registry.iter_mut() {
                if !Weak::ptr_eq(&entry.owner, &owner) || entry.superseded {
                    continue;
                }
                let valid = entry.project == project
                    && match &current {
                        Ok((value, _)) => approval_matches(&entry.approval, value),
                        Err(_) => false,
                    };
                if !valid {
                    entry.superseded = true;
                    changed.push(id.clone());
                }
            }
            changed
        };
        for id in changed {
            self.state().emit(AppEvent::ApprovalChanged { id });
        }
    }

    pub fn connector_pending_approvals(&self) -> Vec<PendingApproval> {
        self.refresh_connector_approvals();
        let owner = Arc::downgrade(&self.0);
        let (_, project) = current_project(self);
        let registry = approvals()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut pending: Vec<PendingApproval> = registry
            .values()
            .filter(|entry| {
                Weak::ptr_eq(&entry.owner, &owner) && !entry.superseded && entry.project == project
            })
            .map(|entry| entry.approval.clone())
            .collect();
        pending.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
        pending
    }

    pub async fn resolve_connector_approval(
        &self,
        id: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let id = id.clone();
        self.on_runtime(async move { handle.resolve_connector_approval_inner(&id, decision).await })
            .await
    }

    pub(crate) fn clear_all_connector_approvals(&self) {
        let owner = Arc::downgrade(&self.0);
        let removed: Vec<ApprovalId> = {
            let mut registry = approvals()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let ids: Vec<ApprovalId> = registry
                .iter()
                .filter(|(_, entry)| Weak::ptr_eq(&entry.owner, &owner))
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                registry.remove(id);
            }
            ids
        };
        if !removed.is_empty() {
            let mut state = self.state();
            for id in removed {
                state.emit(AppEvent::ApprovalChanged { id });
            }
        }
    }

    pub(crate) async fn resolve_connector_approval_inner(
        &self,
        id: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        if decision == ApprovalDecision::Abort {
            let _ = self.peek_valid_approval_entry(id)?;
            return Err(app_error("app.invalid_approval_decision"));
        }
        let entry = self.claim_valid_approval_entry(id)?;
        match decision {
            ApprovalDecision::Deny => {
                self.remove_approval(id);
                logging::info!(approval = %id, decision = "deny", "connector approval resolved");
                Ok(())
            }
            ApprovalDecision::Abort => {
                self.release_approval_claim(id);
                Err(app_error("app.invalid_approval_decision"))
            }
            ApprovalDecision::Approve => match self.persist_grant(&entry).await {
                Ok(()) => {
                    self.remove_approval(id);
                    logging::info!(approval = %id, decision = "approve", "connector approval resolved");
                    Ok(())
                }
                Err(error) if error.code().as_str() == "app.conflict" => {
                    self.remove_approval(id);
                    Err(error)
                }
                Err(error) => {
                    self.release_approval_claim(id);
                    Err(error)
                }
            },
        }
    }

    pub(crate) fn answer_connector_approval_sync(
        &self,
        id: ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        let entry = self.peek_valid_approval_entry(&id)?;
        if decision == ApprovalDecision::Abort {
            return Err(app_error("app.invalid_approval_decision"));
        }
        if decision == ApprovalDecision::Deny {
            let _ = self.claim_valid_approval_entry(&id)?;
            self.remove_approval(&id);
            logging::info!(approval = %id, decision = "deny", "connector approval resolved");
            return Ok(());
        }
        let (value, _) = self.connector_settings_value()?;
        let (_, _, _) = self.validate_grant(&entry, &value)?;
        if tokio::runtime::Handle::try_current().is_err() {
            return self
                .0
                .runtime
                .block_on(self.resolve_connector_approval_inner(&id, decision));
        }
        if self.0.runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
            let handle = self.clone();
            return std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        handle
                            .0
                            .runtime
                            .block_on(handle.resolve_connector_approval_inner(&id, decision))
                    })
                    .join()
                    .map_err(|_| app_error("app.worker_failed"))?
            });
        }
        let _ = self.claim_valid_approval_entry(&id)?;
        let handle = self.clone();
        self.0.runtime.spawn(async move {
            if let Err(error) = handle.persist_grant(&entry).await {
                logging::warn!(
                    approval = %id,
                    error.code = %error.code(),
                    "connector approval persistence failed"
                );
                if error.code().as_str() == "app.conflict" {
                    handle.remove_approval(&id);
                } else {
                    handle.release_approval_claim(&id);
                }
                return;
            }
            handle.remove_approval(&id);
            logging::info!(approval = %id, decision = "approve", "connector approval resolved");
        });
        Ok(())
    }

    fn peek_valid_approval_entry(&self, id: &ApprovalId) -> Result<ApprovalEntry, AppError> {
        let owner = Arc::downgrade(&self.0);
        let (_, project) = current_project(self);
        let entry = {
            let registry = approvals()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(entry) = registry.get(id) else {
                return Err(app_error("app.approval_not_found"));
            };
            if !Weak::ptr_eq(&entry.owner, &owner) {
                return Err(app_error("app.approval_not_found"));
            }
            entry.clone()
        };
        if entry.superseded || entry.in_progress || entry.project != project {
            if entry.superseded || entry.project != project {
                self.remove_approval(id);
            }
            return Err(conflict());
        }
        Ok(entry)
    }

    fn claim_valid_approval_entry(&self, id: &ApprovalId) -> Result<ApprovalEntry, AppError> {
        let owner = Arc::downgrade(&self.0);
        let (_, project) = current_project(self);
        let mut stale = false;
        let result = {
            let mut registry = approvals()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(entry) = registry.get_mut(id) else {
                return Err(app_error("app.approval_not_found"));
            };
            if !Weak::ptr_eq(&entry.owner, &owner) {
                return Err(app_error("app.approval_not_found"));
            }
            if entry.superseded || entry.project != project {
                stale = true;
                Err(conflict())
            } else if entry.in_progress {
                Err(conflict())
            } else {
                entry.in_progress = true;
                Ok(entry.clone())
            }
        };
        if stale {
            self.remove_approval(id);
        }
        result
    }

    fn release_approval_claim(&self, id: &ApprovalId) {
        let mut registry = approvals()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = registry.get_mut(id) {
            entry.in_progress = false;
        }
    }

    fn validate_grant(
        &self,
        entry: &ApprovalEntry,
        value: &Value,
    ) -> Result<(McpServerId, ConnectorGrantScope, ApprovalDigest), AppError> {
        let (server, scope, expected_digest) = match &entry.approval.request {
            ApprovalRequest::ProcessLaunch { server, digest } => {
                (*server, ConnectorGrantScope::ProcessLaunch, *digest)
            }
            ApprovalRequest::NonLoopbackHttp { server, digest } => {
                (*server, ConnectorGrantScope::NonLoopbackHttp, *digest)
            }
            ApprovalRequest::BundleInstall { .. }
            | ApprovalRequest::BundleRemoval { .. }
            | ApprovalRequest::RuntimeProbe { .. }
            | ApprovalRequest::AgentCommand { .. }
            | ApprovalRequest::AgentPatch { .. }
            | ApprovalRequest::GenerationCost { .. }
            | ApprovalRequest::SemanticGenerationGate { .. }
            | ApprovalRequest::SemanticGenerationRequote { .. } => {
                return Err(app_error("app.connector_operation_unavailable"));
            }
        };
        let record = server_record(value, &server)?.ok_or_else(conflict)?;
        if !record.enabled() || !server_available(value, &record)? {
            return Err(conflict());
        }
        let scope_matches = match record.transport() {
            McpTransport::Stdio { .. } => scope == ConnectorGrantScope::ProcessLaunch,
            McpTransport::StreamableHttp { .. } => {
                scope == ConnectorGrantScope::NonLoopbackHttp
                    && requires_non_loopback_approval(record.transport())
            }
            _ => false,
        };
        if !scope_matches {
            return Err(conflict());
        }
        let digest = server_digest(value, &record)?;
        if digest != expected_digest {
            return Err(conflict());
        }
        Ok((server, scope, digest))
    }

    async fn persist_grant(&self, entry: &ApprovalEntry) -> Result<(), AppError> {
        let store = self
            .0
            .settings
            .as_ref()
            .ok_or_else(|| app_error("app.settings_unavailable"))?;
        let file_revision = store.revision();
        let (mut value, _) = self.connector_settings_value()?;
        let (server, scope, digest) = self.validate_grant(entry, &value)?;
        upsert_grant(
            &mut value,
            ConnectorGrant {
                server,
                scope,
                digest,
                granted_at_ms: grant_now_ms(),
            },
        )?;
        store
            .set_if(&file_revision, &[CONNECTORS_KEY], value)
            .await
            .map_err(|error| match error {
                WorkspaceError::Conflict => conflict(),
                other => other.into(),
            })?;
        logging::info!(
            server = %server,
            scope = grant_scope_name(scope),
            "connector grant recorded"
        );
        Ok(())
    }

    pub(crate) fn register_connector_approvals(&self, value: &Value) -> Result<(), AppError> {
        for server in super::connector_settings::servers_from(value)? {
            if !server.enabled() || !server_available(value, &server)? {
                continue;
            }
            let scope = match server.transport() {
                McpTransport::Stdio { .. } => ConnectorGrantScope::ProcessLaunch,
                McpTransport::StreamableHttp { .. }
                    if requires_non_loopback_approval(server.transport()) =>
                {
                    ConnectorGrantScope::NonLoopbackHttp
                }
                McpTransport::StreamableHttp { .. } => continue,
                _ => ConnectorGrantScope::NonLoopbackHttp,
            };
            let digest = server_digest(value, &server)?;
            let granted = super::connector_settings::grant_for(value, &server.id(), scope)?
                .is_some_and(|grant| grant.digest() == &digest);
            if granted {
                continue;
            }
            let subject = approval_subject(scope, &server.id());
            if self.has_active_connector_approval(&subject) {
                continue;
            }
            let request = match scope {
                ConnectorGrantScope::ProcessLaunch => ApprovalRequest::ProcessLaunch {
                    server: server.id(),
                    digest,
                },
                ConnectorGrantScope::NonLoopbackHttp => ApprovalRequest::NonLoopbackHttp {
                    server: server.id(),
                    digest,
                },
            };
            self.register_connector_approval(request, subject)?;
        }
        Ok(())
    }

    fn remove_approval(&self, id: &ApprovalId) {
        approvals()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(id);
        self.state()
            .emit(AppEvent::ApprovalChanged { id: id.clone() });
    }
}

fn approval_matches(approval: &PendingApproval, value: &Value) -> bool {
    let (server, digest) = match approval.request() {
        ApprovalRequest::ProcessLaunch { server, digest }
        | ApprovalRequest::NonLoopbackHttp { server, digest } => (server, digest),
        ApprovalRequest::BundleInstall { .. }
        | ApprovalRequest::BundleRemoval { .. }
        | ApprovalRequest::RuntimeProbe { .. }
        | ApprovalRequest::AgentCommand { .. }
        | ApprovalRequest::AgentPatch { .. }
        | ApprovalRequest::GenerationCost { .. }
        | ApprovalRequest::SemanticGenerationGate { .. }
        | ApprovalRequest::SemanticGenerationRequote { .. } => return true,
    };
    let Ok(Some(record)) = server_record(value, server) else {
        return false;
    };
    let Ok(available) = server_available(value, &record) else {
        return false;
    };
    if !record.enabled() || !available {
        return false;
    }
    match server_digest(value, &record) {
        Ok(current) => &current == digest,
        Err(_) => false,
    }
}
