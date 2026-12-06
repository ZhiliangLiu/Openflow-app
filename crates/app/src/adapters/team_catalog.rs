#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use std::collections::{BTreeMap, BTreeSet};

use agent::{AgentError, TeamCatalog, TeamDefinition, TeamSummary, WorkspaceId};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::PortFuture;

const MAX_TEAM_DEPTH: usize = 8;
const MAX_TEAM_RESOURCES: usize = 512;

pub(crate) struct WorkspaceTeamCatalog {
    workspace: Workspace,
    workspace_id: WorkspaceId,
}

impl WorkspaceTeamCatalog {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
        }
    }

    fn team_root(&self, team_id: &str) -> Result<WorkspacePath, AgentError> {
        if team_id.is_empty() || team_id.contains('/') {
            return Err(AgentError::InvalidCommand("team".to_owned()));
        }
        WorkspacePath::parse(team_id).map_err(|_| AgentError::InvalidCommand("team".to_owned()))
    }

    async fn read_manifest(&self, team_id: &str) -> Result<TeamDefinition, AgentError> {
        let root = self.team_root(team_id)?;
        let path = root
            .join("team.json")
            .map_err(|_| AgentError::InvalidCommand("team".to_owned()))?;
        let content = self
            .workspace
            .read(&path, &CancellationToken::new())
            .await
            .map_err(team_error)?;
        let (bytes, _) = content.into_parts();
        serde_json::from_slice(&bytes).map_err(|_| AgentError::InvalidCommand("team".to_owned()))
    }

    async fn collect_files(
        &self,
        team_id: &str,
        relative: &str,
        depth: usize,
        files: &mut BTreeSet<String>,
    ) -> Result<(), AgentError> {
        if files.len() >= MAX_TEAM_RESOURCES {
            return Err(AgentError::InvalidCommand("team_resources".to_owned()));
        }
        let path = WorkspacePath::parse(&format!("{team_id}/{relative}"))
            .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
        let Some(info) = self.workspace.stat(&path).await.map_err(team_error)? else {
            return Ok(());
        };
        match info.entry_type() {
            EntryType::File => {
                files.insert(relative.to_owned());
                Ok(())
            }
            EntryType::Directory => {
                if depth >= MAX_TEAM_DEPTH {
                    return Ok(());
                }
                let entries = self.workspace.list(&path).await.map_err(team_error)?;
                for entry in entries {
                    let name = entry.path().as_str().rsplit('/').next().unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let child = format!("{relative}/{name}");
                    if entry.entry_type() == EntryType::Directory {
                        Box::pin(self.collect_files(team_id, &child, depth + 1, files)).await?;
                    } else if files.len() < MAX_TEAM_RESOURCES {
                        files.insert(child);
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    async fn load_resources(
        &self,
        team_id: &str,
        definition: &TeamDefinition,
    ) -> Result<BTreeMap<String, Vec<String>>, AgentError> {
        let mut files = BTreeSet::new();
        for member in definition.members.values() {
            if !member.instructions.is_empty() {
                self.collect_files(team_id, &member.instructions, 0, &mut files)
                    .await?;
            }
            for knowledge in &member.knowledge {
                self.collect_files(team_id, &format!("knowledge/{knowledge}"), 0, &mut files)
                    .await?;
            }
            for skill in &member.skills {
                self.collect_files(team_id, &format!("skills/{skill}"), 0, &mut files)
                    .await?;
            }
        }
        let mut resources = BTreeMap::new();
        for relative in files {
            let path = WorkspacePath::parse(&format!("{team_id}/{relative}"))
                .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
            let content = self
                .workspace
                .read(&path, &CancellationToken::new())
                .await
                .map_err(team_error)?;
            let (bytes, _) = content.into_parts();
            let text = String::from_utf8(bytes)
                .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
            resources.insert(relative, text.lines().map(str::to_owned).collect());
        }
        Ok(resources)
    }

    fn apply_resources(definition: &mut TeamDefinition, resources: BTreeMap<String, Vec<String>>) {
        for member in definition.members.values_mut() {
            member.instructions_content = resources
                .get(&member.instructions)
                .map(|lines| lines.join("\n"))
                .unwrap_or_default();
        }
        definition.resources = resources;
    }

    fn validate_definition(definition: &TeamDefinition) -> Result<(), AgentError> {
        if definition.members.is_empty() || !definition.members.contains_key(&definition.entry) {
            return Err(AgentError::InvalidCommand("team_entry".to_owned()));
        }
        Ok(())
    }

    fn resource_allowed(definition: &TeamDefinition, path: &str) -> bool {
        definition.members.values().any(|member| {
            root_allows(&member.instructions, path)
                || member
                    .skills
                    .iter()
                    .any(|skill| root_allows(&format!("skills/{skill}"), path))
                || member
                    .knowledge
                    .iter()
                    .any(|knowledge| root_allows(&format!("knowledge/{knowledge}"), path))
        })
    }
}

impl TeamCatalog for WorkspaceTeamCatalog {
    fn list(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::InvalidCommand("workspace".to_owned()));
            }
            let root = WorkspacePath::parse("")
                .map_err(|_| AgentError::InvalidCommand("team".to_owned()))?;
            let entries = match self.workspace.list(&root).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                    return Ok(Vec::new());
                }
                Err(error) => return Err(team_error(error)),
            };
            let mut summaries = Vec::new();
            for entry in entries {
                if entry.entry_type() != EntryType::Directory {
                    continue;
                }
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                let name = entry
                    .path()
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let Ok(definition) = self.read_manifest(&name).await else {
                    continue;
                };
                summaries.push(TeamSummary::new(
                    name,
                    definition.display_name,
                    definition.description,
                ));
            }
            summaries.sort_by(|left, right| left.name.cmp(&right.name));
            Ok(summaries)
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::InvalidCommand("workspace".to_owned()));
            }
            let mut definition = self.read_manifest(&team_id).await?;
            Self::validate_definition(&definition)?;
            let resources = self.load_resources(&team_id, &definition).await?;
            Self::apply_resources(&mut definition, resources);
            Ok(definition)
        })
    }

    fn write_resource(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        path: String,
        content: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::InvalidCommand("workspace".to_owned()));
            }
            let resource = WorkspacePath::parse(&path)
                .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
            let definition = self.read_manifest(&team_id).await?;
            Self::validate_definition(&definition)?;
            if !Self::resource_allowed(&definition, resource.as_str()) {
                return Err(AgentError::InvalidCommand("team_resource".to_owned()));
            }
            let target = WorkspacePath::parse(&format!("{team_id}/{resource}"))
                .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
            if let Some(parent) = target.parent() {
                self.workspace
                    .create_directory(&parent)
                    .await
                    .map_err(team_error)?;
            }
            self.workspace
                .write(
                    &target,
                    content.as_bytes(),
                    WriteMode::Overwrite { expected: None },
                )
                .await
                .map(|_| ())
                .map_err(team_error)
        })
    }
}

fn team_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::NotFound => AgentError::InvalidCommand("team".to_owned()),
        _ => AgentError::InvalidCommand("team_store".to_owned()),
    }
}

fn root_allows(root: &str, path: &str) -> bool {
    if root.is_empty() {
        return false;
    }
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
}
