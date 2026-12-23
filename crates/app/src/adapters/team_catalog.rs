use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use agent::{AgentError, ResourceSource, TeamCatalog, TeamDefinition, TeamSummary, WorkspaceId};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::PortFuture;
use crate::adapters::attachment_store::sha256_hex;

const MAX_TEAM_DEPTH: usize = 8;
const MAX_TEAM_RESOURCES: usize = 512;

#[derive(Clone, Debug)]
pub(crate) struct PluginTeamRoot {
    plugin_id: String,
    plugin_name: String,
    plugin_version: String,
    package_digest: String,
    teams_dir: PathBuf,
    allowed_teams: Option<HashSet<String>>,
}

impl PluginTeamRoot {
    pub(crate) fn new(
        plugin_id: impl Into<String>,
        plugin_name: impl Into<String>,
        plugin_version: impl Into<String>,
        package_digest: impl Into<String>,
        teams_dir: PathBuf,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            plugin_name: plugin_name.into(),
            plugin_version: plugin_version.into(),
            package_digest: package_digest.into(),
            teams_dir,
            allowed_teams: None,
        }
    }

    pub(crate) fn with_allowed_teams(mut self, teams: Option<HashSet<String>>) -> Self {
        self.allowed_teams = teams;
        self
    }

    pub(crate) fn allows_team(&self, team_name: &str) -> bool {
        self.allowed_teams
            .as_ref()
            .is_none_or(|teams| teams.contains(team_name))
    }
}

pub(crate) struct WorkspaceTeamCatalog {
    workspace: Workspace,
    workspace_id: WorkspaceId,
    plugin_teams: Vec<PluginTeamRoot>,
}

impl WorkspaceTeamCatalog {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
            plugin_teams: Vec::new(),
        }
    }

    pub(crate) fn with_plugin_teams(mut self, plugin_teams: Vec<PluginTeamRoot>) -> Self {
        self.plugin_teams = plugin_teams;
        self
    }

    async fn workspace_path_exists(&self, path: &WorkspacePath) -> Result<bool, AgentError> {
        match self.workspace.stat(path).await {
            Ok(Some(_)) => Ok(true),
            Ok(None) => Ok(false),
            Err(WorkspaceError::NotFound) => Ok(false),
            Err(error) => Err(team_error(error)),
        }
    }

    async fn workspace_team_exists(&self, team_id: &str) -> Result<bool, AgentError> {
        let root = self.team_root(team_id)?;
        let manifest = root
            .join("team.json")
            .map_err(|_| AgentError::InvalidCommand("team".to_owned()))?;
        self.workspace_path_exists(&manifest).await
    }

    fn plugin_team_directory(&self, team_id: &str) -> Option<(&PluginTeamRoot, PathBuf)> {
        for root in &self.plugin_teams {
            if !root.allows_team(team_id) {
                continue;
            }
            let directory = root.teams_dir.join(team_id);
            if fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir()) {
                return Some((root, directory));
            }
        }
        None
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

    fn load_plugin_resources(
        &self,
        directory: &Path,
        definition: &TeamDefinition,
    ) -> Result<BTreeMap<String, Vec<String>>, AgentError> {
        let mut files = BTreeSet::new();
        for member in definition.members.values() {
            if !member.instructions.is_empty() {
                collect_plugin_files(directory, &member.instructions, 0, &mut files)?;
            }
            for knowledge in &member.knowledge {
                collect_plugin_files(directory, &format!("knowledge/{knowledge}"), 0, &mut files)?;
            }
            for skill in &member.skills {
                collect_plugin_files(directory, &format!("skills/{skill}"), 0, &mut files)?;
            }
        }
        let mut resources = BTreeMap::new();
        for relative in files {
            let path = plugin_confined_path(directory, &relative)?;
            let bytes = fs::read(&path)
                .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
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
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => Vec::new(),
                Err(error) => return Err(team_error(error)),
            };
            let mut summaries = Vec::new();
            let mut seen: BTreeSet<String> = BTreeSet::new();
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
                seen.insert(name.clone());
                summaries.push(
                    TeamSummary::new(name, definition.display_name, definition.description)
                        .with_source(ResourceSource::Project),
                );
            }
            for root in &self.plugin_teams {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                let entries = match fs::read_dir(&root.teams_dir) {
                    Ok(entries) => entries,
                    Err(error) => {
                        if error.kind() != std::io::ErrorKind::NotFound {
                            logging::debug!(error = %error, "app.plugin_skipped");
                        }
                        continue;
                    }
                };
                let mut directories = Vec::new();
                for entry in entries {
                    let Ok(entry) = entry else {
                        continue;
                    };
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if !file_type.is_dir() {
                        continue;
                    }
                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if !valid_plugin_segment(&name) || !root.allows_team(&name) {
                        continue;
                    }
                    directories.push((name, entry.path()));
                }
                directories.sort_by(|left, right| left.0.cmp(&right.0));
                for (name, directory) in directories {
                    if cancel.is_cancelled() {
                        return Err(AgentError::Cancelled);
                    }
                    let Some((definition, sha256)) = try_read_plugin_manifest(&directory) else {
                        continue;
                    };
                    if !seen.insert(name.clone()) {
                        continue;
                    }
                    summaries.push(
                        TeamSummary::new(name, definition.display_name, definition.description)
                            .with_source(ResourceSource::Plugin {
                                id: root.plugin_id.clone(),
                                name: root.plugin_name.clone(),
                                version: root.plugin_version.clone(),
                                package_digest: root.package_digest.clone(),
                                sha256,
                            }),
                    );
                }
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
            if self.workspace_team_exists(&team_id).await? {
                let mut definition = self.read_manifest(&team_id).await?;
                Self::validate_definition(&definition)?;
                let resources = self.load_resources(&team_id, &definition).await?;
                Self::apply_resources(&mut definition, resources);
                return Ok(definition);
            }
            let (_, directory) = self
                .plugin_team_directory(&team_id)
                .ok_or_else(|| AgentError::InvalidCommand("team".to_owned()))?;
            let mut definition = read_plugin_manifest(&directory)?;
            Self::validate_definition(&definition)?;
            let resources = self.load_plugin_resources(&directory, &definition)?;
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
            if !self.workspace_team_exists(&team_id).await? {
                if self.plugin_team_directory(&team_id).is_some() {
                    return Err(plugin_read_only_error());
                }
                return Err(AgentError::InvalidCommand("team".to_owned()));
            }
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

fn plugin_read_only_error() -> AgentError {
    AgentError::InvalidCommand("plugins.read_only".to_owned())
}

fn valid_plugin_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.contains('\\')
        && !segment.contains('\0')
}

fn try_read_plugin_manifest(directory: &Path) -> Option<(TeamDefinition, String)> {
    let path = directory.join("team.json");
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(definition) => Some((definition, sha256_hex(&bytes))),
        Err(error) => {
            logging::debug!(error = %error, "app.plugin_skipped");
            None
        }
    }
}

fn read_plugin_manifest(directory: &Path) -> Result<TeamDefinition, AgentError> {
    let path = directory.join("team.json");
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| AgentError::InvalidCommand("team".to_owned()))?;
    if !metadata.is_file() {
        return Err(AgentError::InvalidCommand("team".to_owned()));
    }
    let bytes = fs::read(&path)
        .map_err(|_| AgentError::InvalidCommand("team".to_owned()))?;
    serde_json::from_slice(&bytes).map_err(|_| AgentError::InvalidCommand("team".to_owned()))
}

fn plugin_confined_path(root: &Path, relative: &str) -> Result<PathBuf, AgentError> {
    let canonical_root = fs::canonicalize(root)
        .map_err(|_| AgentError::InvalidCommand("team_store".to_owned()))?;
    let path = plugin_relative_path(root, relative)
        .ok_or_else(|| AgentError::InvalidCommand("team_resource".to_owned()))?;
    let resolved = fs::canonicalize(&path)
        .map_err(|_| AgentError::InvalidCommand("team_resource".to_owned()))?;
    if !resolved.starts_with(&canonical_root) {
        return Err(AgentError::InvalidCommand("team_resource".to_owned()));
    }
    Ok(resolved)
}

fn plugin_relative_path(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = PathBuf::from(root);
    let mut count = 0_usize;
    for segment in relative.split('/') {
        if !valid_plugin_segment(segment) {
            return None;
        }
        path.push(segment);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    Some(path)
}

fn collect_plugin_files(
    team_root: &Path,
    relative: &str,
    depth: usize,
    files: &mut BTreeSet<String>,
) -> Result<(), AgentError> {
    if files.len() >= MAX_TEAM_RESOURCES {
        return Err(AgentError::InvalidCommand("team_resources".to_owned()));
    }
    let path = plugin_relative_path(team_root, relative)
        .ok_or_else(|| AgentError::InvalidCommand("team_resource".to_owned()))?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(AgentError::InvalidCommand("team_store".to_owned())),
    };
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    let path = plugin_confined_path(team_root, relative)?;
    if metadata.is_file() {
        files.insert(relative.to_owned());
        return Ok(());
    }
    if metadata.is_dir() {
        if depth >= MAX_TEAM_DEPTH {
            return Ok(());
        }
        let entries = fs::read_dir(&path)
            .map_err(|_| AgentError::InvalidCommand("team_store".to_owned()))?;
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_plugin_segment(&name) {
                continue;
            }
            let child = format!("{relative}/{name}");
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                collect_plugin_files(team_root, &child, depth + 1, files)?;
            } else if file_type.is_file() && files.len() < MAX_TEAM_RESOURCES {
                files.insert(child);
            }
        }
    }
    Ok(())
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

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;

    fn write_plugin_team(root: &Path, name: &str, display_name: &str, instructions: &str) {
        let directory = root.join(name);
        fs::create_dir_all(directory.join("members")).expect("team directory");
        let manifest = serde_json::json!({
            "name": name,
            "displayName": display_name,
            "description": format!("{display_name} description"),
            "version": "1.0.0",
            "entry": "lead",
            "members": {
                "lead": {
                    "description": "Leads",
                    "instructions": "members/lead.md"
                }
            }
        });
        fs::write(directory.join("team.json"), manifest.to_string()).expect("team manifest");
        fs::write(directory.join("members/lead.md"), instructions).expect("team instructions");
    }

    #[tokio::test]
    async fn plugin_teams_respect_allowed_team_selection() {
        let workspace_directory = tempfile::tempdir().expect("workspace directory");
        let teams_directory = tempfile::tempdir().expect("teams directory");
        write_plugin_team(
            teams_directory.path(),
            "alpha-team",
            "Alpha Team",
            "Alpha instructions\n",
        );
        write_plugin_team(
            teams_directory.path(),
            "beta-team",
            "Beta Team",
            "Beta instructions\n",
        );
        let workspace_id = WorkspaceId::new();

        let root = WorkspaceRoot::open(workspace_directory.path())
            .await
            .expect("workspace root");
        let catalog = WorkspaceTeamCatalog::new(root, workspace_id.clone()).with_plugin_teams(vec![
            PluginTeamRoot::new(
                "example.teams",
                "Teams Plugin",
                "1.0.0",
                "digest",
                teams_directory.path().to_path_buf(),
            ),
        ]);
        let summaries = catalog
            .list(workspace_id.clone(), CancellationToken::new())
            .await
            .expect("all plugin teams");
        assert_eq!(summaries.len(), 2);
        assert!(summaries.iter().any(|summary| summary.name == "alpha-team"));
        assert!(summaries.iter().any(|summary| summary.name == "beta-team"));
        let alpha = catalog
            .load(
                workspace_id.clone(),
                "alpha-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect("default alpha team");
        assert_eq!(
            alpha
                .members
                .get("lead")
                .expect("alpha lead")
                .instructions_content,
            "Alpha instructions"
        );
        let beta = catalog
            .load(
                workspace_id.clone(),
                "beta-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect("default beta team");
        assert_eq!(
            beta.members
                .get("lead")
                .expect("beta lead")
                .instructions_content,
            "Beta instructions"
        );

        let allowed: HashSet<String> = ["alpha-team".to_owned()].into_iter().collect();
        let root = WorkspaceRoot::open(workspace_directory.path())
            .await
            .expect("workspace root");
        let catalog = WorkspaceTeamCatalog::new(root, workspace_id.clone()).with_plugin_teams(vec![
            PluginTeamRoot::new(
                "example.teams",
                "Teams Plugin",
                "1.0.0",
                "digest",
                teams_directory.path().to_path_buf(),
            )
            .with_allowed_teams(Some(allowed)),
        ]);
        let summaries = catalog
            .list(workspace_id.clone(), CancellationToken::new())
            .await
            .expect("filtered plugin teams");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "alpha-team");
        let alpha = catalog
            .load(
                workspace_id.clone(),
                "alpha-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect("selected alpha team");
        assert_eq!(
            alpha
                .members
                .get("lead")
                .expect("selected alpha lead")
                .instructions_content,
            "Alpha instructions"
        );
        let hidden = catalog
            .load(
                workspace_id.clone(),
                "beta-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect_err("disabled beta team");
        assert!(matches!(hidden, AgentError::InvalidCommand(_)));
    }
}
