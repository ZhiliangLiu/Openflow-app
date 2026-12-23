use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Weak;

use agent::{
    AgentError, PromptResources, ResourceSource, SkillCatalog, SkillEntry, WorkspaceId,
    extensions::PluginRef,
};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath};

use crate::adapters::attachment_store::sha256_hex;
use crate::builtin_assets::{
    BuiltinSkillCategory, builtin_skills, find_builtin_skill, find_builtin_skill_reference,
    is_protocol_skill,
};
use crate::plugin_assistant::AssistantPluginSnapshot;
use crate::{AppHandle, PortFuture, Shared};

const PROJECT_INSTRUCTIONS_PATHS: [&str; 1] = ["AGENTS.md"];
const PROJECT_SKILLS_ROOTS: [&str; 2] = [".agents/skills", ".agent/skills"];
const GLOBAL_SKILLS_ROOT: &str = "skills";
const MAX_SKILL_BYTES: u64 = 256 * 1024;
const MAX_PROJECT_INSTRUCTIONS_BYTES: u64 = 64 * 1024;

pub(crate) struct AppSkillCatalog {
    handle: Weak<Shared>,
}

impl AppSkillCatalog {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedSkillDocument {
    pub(crate) name: String,
    pub(crate) scope: &'static str,
    pub(crate) location: String,
    pub(crate) content: String,
}

impl SkillCatalog for AppSkillCatalog {
    fn load(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::Cancelled);
            };
            let project_workspace = project_workspace_for_id(&handle, &workspace);
            let mut resources = PromptResources {
                platform: std::env::consts::OS.to_owned(),
                time_zone: "UTC".to_owned(),
                system_prompt: agent_system_prompt(&handle),
                ..PromptResources::default()
            };
            let mut seen_skills = HashSet::new();
            for builtin in builtin_skills() {
                if builtin.category == BuiltinSkillCategory::Protocol
                    && seen_skills.insert(builtin.name.to_owned())
                {
                    resources.skills.push(SkillEntry {
                        name: builtin.name.to_owned(),
                        display_name: builtin.display_name.to_owned(),
                        description: builtin.description.to_owned(),
                        location: builtin.location.to_owned(),
                        disable_model_invocation: false,
                        source: ResourceSource::Builtin,
                    });
                }
            }
            if let Some(project_ws) = project_workspace {
                if let Some(text) =
                    read_first_text(&project_ws, &PROJECT_INSTRUCTIONS_PATHS, &cancel).await?
                {
                    resources.instructions = text;
                }
                for root in PROJECT_SKILLS_ROOTS {
                    collect_skills(
                        &project_ws,
                        root,
                        ResourceSource::Project,
                        &mut seen_skills,
                        &mut resources.skills,
                        &cancel,
                    )
                    .await?;
                }
            }
            if let Some(user_root) = handle.user_root().await {
                let user_ws = Workspace::new(user_root);
                collect_skills(
                    &user_ws,
                    GLOBAL_SKILLS_ROOT,
                    ResourceSource::User,
                    &mut seen_skills,
                    &mut resources.skills,
                    &cancel,
                )
                .await?;
            }
            match crate::personalization::read_personalization_for_prompt(
                &handle,
                crate::PersonalizationDocument::Agents,
            )
            .await
            {
                Ok(Some(text)) => resources.global_instructions = text,
                Ok(None) => {}
                Err(error) => logging::warn!(
                    error.code = %error.code(),
                    target = "agents",
                    "app.personalization_document_unavailable"
                ),
            }
            if memory_enabled(&handle) {
                match crate::personalization::read_personalization_for_prompt(
                    &handle,
                    crate::PersonalizationDocument::Memory,
                )
                .await
                {
                    Ok(Some(text)) => resources.memory = Some(text),
                    Ok(None) => {}
                    Err(error) => logging::warn!(
                        error.code = %error.code(),
                        target = "memory",
                        "app.personalization_document_unavailable"
                    ),
                }
            }
            if let Ok(data_root) = handle.data_root().await {
                let data_ws = Workspace::new(data_root);
                collect_skills(
                    &data_ws,
                    GLOBAL_SKILLS_ROOT,
                    ResourceSource::User,
                    &mut seen_skills,
                    &mut resources.skills,
                    &cancel,
                )
                .await?;
            }
            for builtin in builtin_skills() {
                if builtin.category == BuiltinSkillCategory::Creative
                    && seen_skills.insert(builtin.name.to_owned())
                {
                    resources.skills.push(SkillEntry {
                        name: builtin.name.to_owned(),
                        display_name: builtin.display_name.to_owned(),
                        description: builtin.description.to_owned(),
                        location: builtin.location.to_owned(),
                        disable_model_invocation: false,
                        source: ResourceSource::Builtin,
                    });
                }
            }
            for snapshot in handle.0.plugins.assistant_plugin_snapshot() {
                if !snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::Skills)
                {
                    continue;
                }
                let Some(unpacked) = snapshot.unpacked_dir.as_deref() else {
                    continue;
                };
                collect_plugin_skills(
                    unpacked,
                    &snapshot,
                    &mut seen_skills,
                    &mut resources.skills,
                    &cancel,
                )?;
            }
            Ok(resources)
        })
    }

    fn read(
        &self,
        workspace: WorkspaceId,
        name: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Option<String>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::Cancelled);
            };
            Ok(
                read_skill_content(&handle, &workspace, &name, None, &cancel)
                    .await?
                    .map(|document| document.content),
            )
        })
    }
}

pub(crate) async fn read_skill_content(
    handle: &AppHandle,
    workspace_id: &WorkspaceId,
    raw_name: &str,
    reference: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Option<ResolvedSkillDocument>, AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let name = raw_name.trim().trim_matches('/');
    if name.is_empty() || name.contains("..") {
        return Ok(None);
    }
    let reference_path = reference.map(str::trim).filter(|value| !value.is_empty());
    let relative_target = match reference_path {
        Some(path) => {
            let clean = path
                .split('#')
                .next()
                .unwrap_or(path)
                .trim_start_matches("./")
                .trim_matches('/');
            let Ok(parsed) = WorkspacePath::parse(clean) else {
                return Ok(None);
            };
            parsed.as_str().to_owned()
        }
        None => "SKILL.md".to_owned(),
    };
    if is_protocol_skill(name) {
        if relative_target != "SKILL.md" {
            return Ok(None);
        }
        return Ok(
            find_builtin_skill(name).map(|builtin| ResolvedSkillDocument {
                name: builtin.name.to_owned(),
                scope: "builtin-protocol",
                location: builtin.location.to_owned(),
                content: builtin.content.to_owned(),
            }),
        );
    }
    if name.starts_with("plugin://") {
        return Ok(read_plugin_skill_uri(
            handle,
            name,
            &relative_target,
            reference_path.is_some(),
        ));
    }
    if let Some(project_ws) = project_workspace_for_id(handle, workspace_id) {
        for root in PROJECT_SKILLS_ROOTS {
            match read_skill_from_workspace(
                &project_ws,
                root,
                name,
                &relative_target,
                "project",
                cancel,
            )
            .await?
            {
                SkillLookup::Resolved(document) => return Ok(document),
                SkillLookup::Missing => {}
            }
        }
    }
    if let Some(user_root) = handle.user_root().await {
        let user_ws = Workspace::new(user_root);
        match read_skill_from_workspace(
            &user_ws,
            GLOBAL_SKILLS_ROOT,
            name,
            &relative_target,
            "global",
            cancel,
        )
        .await?
        {
            SkillLookup::Resolved(document) => return Ok(document),
            SkillLookup::Missing => {}
        }
    }
    if let Ok(data_root) = handle.data_root().await {
        let data_ws = Workspace::new(data_root);
        match read_skill_from_workspace(
            &data_ws,
            GLOBAL_SKILLS_ROOT,
            name,
            &relative_target,
            "global",
            cancel,
        )
        .await?
        {
            SkillLookup::Resolved(document) => return Ok(document),
            SkillLookup::Missing => {}
        }
    }
    if let Some(reference) = find_builtin_skill_reference(name, &relative_target) {
        return Ok(Some(ResolvedSkillDocument {
            name: name.to_owned(),
            scope: "builtin",
            location: format!("builtin://skills/{}/{relative_target}", reference.skill),
            content: reference.content.to_owned(),
        }));
    }
    if relative_target == "SKILL.md"
        && let Some(builtin) = find_builtin_skill(name)
    {
        return Ok(Some(ResolvedSkillDocument {
            name: builtin.name.to_owned(),
            scope: "builtin",
            location: builtin.location.to_owned(),
            content: builtin.content.to_owned(),
        }));
    }
    for snapshot in handle.0.plugins.assistant_plugin_snapshot() {
        if !snapshot
            .switches
            .enabled(plugins::AssistantContribution::Skills)
        {
            continue;
        }
        let Some(unpacked) = snapshot.unpacked_dir.as_deref() else {
            continue;
        };
        match read_plugin_skill_from_root(
            unpacked,
            &snapshot,
            name,
            &relative_target,
            reference_path.is_some(),
        ) {
            SkillLookup::Missing => {}
            SkillLookup::Resolved(document) => return Ok(document),
        }
    }
    Ok(None)
}

fn valid_plugin_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.contains('\\')
        && !segment.contains('\0')
}

fn parse_plugin_uri(uri: &str) -> Option<(&str, Vec<String>)> {
    let rest = uri.strip_prefix("plugin://")?;
    let (plugin_id, path) = rest.split_once('/')?;
    if plugin_id.is_empty() {
        return None;
    }
    let segments: Vec<String> = path.split('/').map(str::to_owned).collect();
    if segments.is_empty()
        || segments
            .iter()
            .any(|segment| !valid_plugin_segment(segment))
    {
        return None;
    }
    Some((plugin_id, segments))
}

fn resolve_plugin_path(unpacked: &Path, segments: &[String]) -> Option<PathBuf> {
    let root = fs::canonicalize(unpacked).ok()?;
    let mut path = PathBuf::from(unpacked);
    for segment in segments {
        if !valid_plugin_segment(segment) {
            return None;
        }
        path.push(segment);
    }
    let resolved = fs::canonicalize(&path).ok()?;
    resolved.starts_with(&root).then_some(resolved)
}

fn read_plugin_text(path: &Path) -> Option<String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                logging::debug!(error = %error, "app.skill_file_unavailable");
            }
            return None;
        }
    };
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_SKILL_BYTES
    {
        return None;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::debug!(error = %error, "app.skill_file_unavailable");
            return None;
        }
    };
    String::from_utf8(bytes).ok()
}

fn plugin_skill_directories(unpacked: &Path) -> Vec<(String, PathBuf)> {
    let root = unpacked.join("skills");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                logging::debug!(error = %error, "app.skill_directory_unavailable");
            }
            return Vec::new();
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
        let Some(folder) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !valid_plugin_segment(&folder) {
            continue;
        }
        directories.push((folder, entry.path()));
    }
    directories.sort_by(|left, right| left.0.cmp(&right.0));
    directories
}

fn plugin_skill_source(plugin: &PluginRef, sha256: String) -> ResourceSource {
    ResourceSource::Plugin {
        id: plugin.id.clone(),
        name: plugin.name.clone(),
        version: plugin.version.clone(),
        package_digest: plugin.package_digest.clone(),
        sha256,
    }
}

fn collect_plugin_skills(
    unpacked: &Path,
    snapshot: &AssistantPluginSnapshot,
    seen: &mut HashSet<String>,
    skills: &mut Vec<SkillEntry>,
    cancel: &CancellationToken,
) -> Result<(), AgentError> {
    let plugin = &snapshot.plugin;
    for (folder, directory) in plugin_skill_directories(unpacked) {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if !snapshot.content_allows_skill(&folder) {
            continue;
        }
        let skill_file = directory.join("SKILL.md");
        let Some(text) = read_plugin_text(&skill_file) else {
            continue;
        };
        let location = format!("plugin://{}/skills/{folder}/SKILL.md", plugin.id);
        let parsed = parse_skill(
            &folder,
            &location,
            &text,
            plugin_skill_source(plugin, sha256_hex(text.as_bytes())),
        );
        if is_protocol_skill(&parsed.name) {
            continue;
        }
        if seen.insert(parsed.name.clone()) {
            skills.push(parsed);
        }
    }
    Ok(())
}

fn read_plugin_skill_from_root(
    unpacked: &Path,
    snapshot: &AssistantPluginSnapshot,
    name: &str,
    relative_target: &str,
    has_reference: bool,
) -> SkillLookup {
    let plugin = &snapshot.plugin;
    for (folder, directory) in plugin_skill_directories(unpacked) {
        if !snapshot.content_allows_skill(&folder) {
            continue;
        }
        let skill_file = directory.join("SKILL.md");
        let Some(text) = read_plugin_text(&skill_file) else {
            continue;
        };
        let location = format!("plugin://{}/skills/{folder}/SKILL.md", plugin.id);
        let source = plugin_skill_source(plugin, sha256_hex(text.as_bytes()));
        let parsed = parse_skill(&folder, &location, &text, source);
        if parsed.name != name {
            continue;
        }
        if !has_reference || relative_target == "SKILL.md" {
            return SkillLookup::Resolved(Some(ResolvedSkillDocument {
                name: parsed.name,
                scope: "plugin",
                location,
                content: text,
            }));
        }
        let mut segments = vec!["skills".to_owned(), folder];
        segments.extend(
            relative_target
                .split('/')
                .filter(|segment| !segment.is_empty())
                .map(str::to_owned),
        );
        let Some(path) = resolve_plugin_path(unpacked, &segments) else {
            return SkillLookup::Resolved(None);
        };
        let target_location = format!("plugin://{}/{}", plugin.id, segments.join("/"));
        return match read_plugin_text(&path) {
            Some(content) => SkillLookup::Resolved(Some(ResolvedSkillDocument {
                name: parsed.name,
                scope: "plugin",
                location: target_location,
                content,
            })),
            None => SkillLookup::Resolved(None),
        };
    }
    SkillLookup::Missing
}

fn read_plugin_skill_uri(
    handle: &AppHandle,
    uri: &str,
    relative_target: &str,
    has_reference: bool,
) -> Option<ResolvedSkillDocument> {
    let (plugin_id, segments) = parse_plugin_uri(uri)?;
    if segments.len() < 2 || segments[0] != "skills" {
        return None;
    }
    let folder = segments.get(1)?.clone();
    let snapshot = handle
        .0
        .plugins
        .assistant_plugin_snapshot()
        .into_iter()
        .find(|snapshot| {
            snapshot.plugin_id.as_str() == plugin_id
                && snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::Skills)
                && snapshot.content_allows_skill(&folder)
        })?;
    let unpacked = snapshot.unpacked_dir.as_deref()?;
    let target_segments: Vec<String> = if has_reference {
        let mut base = segments[..segments.len() - 1].to_vec();
        base.extend(
            relative_target
                .split('/')
                .filter(|segment| !segment.is_empty())
                .map(str::to_owned),
        );
        base
    } else {
        segments
    };
    if target_segments.len() < 3 {
        return None;
    }
    let path = resolve_plugin_path(unpacked, &target_segments)?;
    let content = read_plugin_text(&path)?;
    let location = format!("plugin://{plugin_id}/{}", target_segments.join("/"));
    let name = if target_segments.last().map(String::as_str) == Some("SKILL.md") {
        let source = plugin_skill_source(&snapshot.plugin, sha256_hex(content.as_bytes()));
        parse_skill(&folder, &location, &content, source).name
    } else {
        folder
    };
    Some(ResolvedSkillDocument {
        name,
        scope: "plugin",
        location,
        content,
    })
}

enum SkillLookup {
    Missing,
    Resolved(Option<ResolvedSkillDocument>),
}

async fn read_skill_from_workspace(
    workspace: &Workspace,
    root_path: &str,
    name: &str,
    relative_target: &str,
    scope: &'static str,
    cancel: &CancellationToken,
) -> Result<SkillLookup, AgentError> {
    let Ok(root) = WorkspacePath::parse(root_path) else {
        return Ok(SkillLookup::Missing);
    };
    let mut entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
            return Ok(SkillLookup::Missing);
        }
        Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
        Err(error) => {
            logging::debug!(error = %error, "app.skill_directory_unavailable");
            return Ok(SkillLookup::Missing);
        }
    };
    entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if entry.entry_type() != EntryType::Directory {
            continue;
        }
        let Ok(skill_file) = entry.path().join("SKILL.md") else {
            continue;
        };
        let skill_text = match workspace
            .read_limited(&skill_file, MAX_SKILL_BYTES, cancel)
            .await
        {
            Ok(content) => match String::from_utf8(content.into_parts().0) {
                Ok(text) => text,
                Err(_) => continue,
            },
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => {
                logging::debug!(error = %error, "app.skill_file_unavailable");
                continue;
            }
        };
        let folder_name = entry
            .path()
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let source = match scope {
            "project" => ResourceSource::Project,
            "global" => ResourceSource::User,
            _ => ResourceSource::Builtin,
        };
        if folder_name.is_empty()
            || parse_skill(&folder_name, skill_file.as_str(), &skill_text, source).name != name
        {
            continue;
        }
        if relative_target == "SKILL.md" {
            return Ok(SkillLookup::Resolved(Some(ResolvedSkillDocument {
                name: name.to_owned(),
                scope,
                location: skill_file.as_str().to_owned(),
                content: skill_text,
            })));
        }
        let candidate = format!("{}/{relative_target}", entry.path().as_str());
        let Ok(path) = WorkspacePath::parse(&candidate) else {
            return Ok(SkillLookup::Resolved(None));
        };
        return match workspace.read_limited(&path, MAX_SKILL_BYTES, cancel).await {
            Ok(content) => Ok(SkillLookup::Resolved(
                String::from_utf8(content.into_parts().0)
                    .ok()
                    .map(|content| ResolvedSkillDocument {
                        name: name.to_owned(),
                        scope,
                        location: candidate,
                        content,
                    }),
            )),
            Err(WorkspaceError::Cancelled) => Err(AgentError::Cancelled),
            Err(error) => {
                logging::debug!(error = %error, "app.skill_reference_unavailable");
                Ok(SkillLookup::Resolved(None))
            }
        };
    }
    Ok(SkillLookup::Missing)
}

fn project_workspace_for_id(handle: &AppHandle, workspace: &WorkspaceId) -> Option<Workspace> {
    let state = handle.state();
    state.project.as_ref().and_then(|project| {
        let expected = format!("project-{}", project.id);
        if workspace.as_str() == expected {
            Some(project.workspace.clone())
        } else {
            None
        }
    })
}

pub(crate) fn agent_system_prompt(handle: &AppHandle) -> Option<String> {
    let store = handle.0.settings.as_ref()?;
    let snapshot = store.snapshot();
    let value = snapshot
        .get("settings")
        .and_then(|settings| settings.get("agentSystemPrompt"))
        .or_else(|| snapshot.get("agentSystemPrompt"))
        .and_then(serde_json::Value::as_str)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

pub(crate) fn memory_enabled(handle: &AppHandle) -> bool {
    let Some(store) = &handle.0.settings else {
        return true;
    };
    let snapshot = store.snapshot();
    let value = snapshot
        .get("settings")
        .and_then(|settings| settings.get("personalization"))
        .and_then(|personalization| personalization.get("memoryEnabled"))
        .or_else(|| {
            snapshot
                .get("personalization")
                .and_then(|personalization| personalization.get("memoryEnabled"))
        });
    !matches!(value.and_then(serde_json::Value::as_bool), Some(false))
}

async fn read_first_text(
    workspace: &Workspace,
    candidates: &[&str],
    cancel: &CancellationToken,
) -> Result<Option<String>, AgentError> {
    for candidate in candidates {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let Ok(path) = WorkspacePath::parse(candidate) else {
            continue;
        };
        match workspace
            .read_range(&path, 0..MAX_PROJECT_INSTRUCTIONS_BYTES, cancel)
            .await
        {
            Ok(bytes) => {
                return Ok(Some(String::from_utf8_lossy(&bytes).into_owned()));
            }
            Err(WorkspaceError::NotFound) => {}
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => {
                logging::warn!(error.code = %error.code(), "app.instructions_file_read_failed");
                return Err(AgentError::SessionStoreIo);
            }
        }
    }
    Ok(None)
}

async fn collect_skills(
    workspace: &Workspace,
    root_path: &str,
    source: ResourceSource,
    seen: &mut HashSet<String>,
    skills: &mut Vec<SkillEntry>,
    cancel: &CancellationToken,
) -> Result<(), AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let Ok(root) = WorkspacePath::parse(root_path) else {
        return Ok(());
    };
    let mut entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => return Ok(()),
        Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
        Err(error) => {
            logging::debug!(error = %error, "app.skill_directory_unavailable");
            return Ok(());
        }
    };
    entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if entry.entry_type() != EntryType::Directory {
            continue;
        }
        let Ok(skill_file) = entry.path().join("SKILL.md") else {
            continue;
        };
        let bytes = match workspace
            .read_limited(&skill_file, MAX_SKILL_BYTES, cancel)
            .await
        {
            Ok(content) => content.into_parts().0,
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => {
                logging::debug!(error = %error, "app.skill_file_unavailable");
                continue;
            }
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let folder_name = entry
            .path()
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        if folder_name.is_empty() {
            continue;
        }
        let parsed = parse_skill(&folder_name, skill_file.as_str(), &text, source.clone());
        if is_protocol_skill(&parsed.name) {
            continue;
        }
        if seen.insert(parsed.name.clone()) {
            skills.push(parsed);
        }
    }
    Ok(())
}

fn parse_skill(
    folder_name: &str,
    location: &str,
    content: &str,
    source: ResourceSource,
) -> SkillEntry {
    let mut name = folder_name.to_owned();
    let mut display_name = folder_name.to_owned();
    let mut description = String::new();
    let mut disable_model_invocation = false;
    let trimmed = content.trim_start_matches('\u{feff}');
    let mut lines = trimmed.lines();
    if lines
        .next()
        .is_some_and(|first| first.trim_end_matches('\r') == "---")
    {
        let mut frontmatter_lines = Vec::new();
        let mut closed = false;
        for line in lines {
            let clean = line.trim_end_matches('\r');
            if clean == "---" {
                closed = true;
                break;
            }
            frontmatter_lines.push(clean);
        }
        if closed {
            for line in frontmatter_lines {
                let Some((raw_key, raw_value)) = line.split_once(':') else {
                    continue;
                };
                let key = raw_key.trim();
                let value = raw_value.trim().trim_matches('"').trim_matches('\'');
                match key {
                    "name" if !value.is_empty() => name = value.to_owned(),
                    "displayName" | "display_name" if !value.is_empty() => {
                        display_name = value.to_owned();
                    }
                    "description" => description = value.to_owned(),
                    "disable-model-invocation" | "disableModelInvocation" => {
                        disable_model_invocation = value.eq_ignore_ascii_case("true");
                    }
                    _ => {}
                }
            }
        }
    }
    SkillEntry {
        name,
        display_name,
        description,
        location: location.to_owned(),
        disable_model_invocation,
        source,
    }
}

#[cfg(all(test, feature = "test-support"))]
mod workspace_tests {
    use std::sync::Arc;

    use super::*;
    use crate::NewSemanticProject;
    use crate::PersonalizationDocument;
    use crate::test_support::TestAppHarness;

    #[tokio::test]
    async fn global_instructions_use_the_settings_source_and_migrate_legacy_data_copy() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let cancel = CancellationToken::new();
        std::fs::write(
            harness.data_directory().join("AGENTS.md"),
            "Legacy data instructions",
        )
        .expect("legacy instructions");

        let migrated = crate::personalization::read_personalization_for_prompt(
            &handle,
            PersonalizationDocument::Agents,
        )
        .await
        .expect("read instructions")
        .expect("migrated instructions");
        assert_eq!(migrated, "Legacy data instructions");
        let user_path = harness.data_directory().join("user/AGENTS.md");
        assert_eq!(
            std::fs::read_to_string(&user_path).expect("user instructions"),
            "Legacy data instructions"
        );

        let snapshot = handle
            .personalization_document(PersonalizationDocument::Agents)
            .await
            .expect("snapshot");
        handle
            .save_personalization_document(
                PersonalizationDocument::Agents,
                snapshot.revision(),
                "Updated instructions".to_owned(),
            )
            .await
            .expect("save instructions");
        assert_eq!(
            std::fs::read_to_string(&user_path).expect("updated user instructions"),
            "Updated instructions"
        );

        let catalog = AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let resources = catalog
            .load(WorkspaceId::new(), cancel)
            .await
            .expect("load resources");
        assert_eq!(resources.global_instructions, "Updated instructions");
        assert_eq!(
            std::fs::read_to_string(harness.data_directory().join("AGENTS.md"))
                .expect("legacy file kept"),
            "Legacy data instructions"
        );
    }

    #[tokio::test]
    async fn skill_reference_is_locked_to_the_source_of_the_read_body() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let cancel = CancellationToken::new();
        let project_directory = tempfile::tempdir().expect("project directory");
        let project_path = project_directory.path().join("project");
        std::fs::create_dir_all(&project_path).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(project_path.clone(), "Skills"))
            .await
            .expect("create project");
        let project_id = handle
            .state()
            .project
            .as_ref()
            .map(|project| project.id)
            .expect("project");
        let project_workspace =
            WorkspaceId::parse(&format!("project-{project_id}")).expect("workspace id");
        let workflow = project_path.join(".agents/skills/workflow");
        std::fs::create_dir_all(&workflow).expect("workflow directory");
        std::fs::write(
            workflow.join("SKILL.md"),
            "---\nname: workflow\ndescription: Project workflow.\n---\n\n# Project workflow\n",
        )
        .expect("workflow");
        std::fs::write(workflow.join("local.md"), "local reference").expect("local reference");

        let project_reference = read_skill_content(
            &handle,
            &project_workspace,
            "workflow",
            Some("references/responseStyle.md"),
            &cancel,
        )
        .await
        .expect("project reference");
        assert!(
            project_reference.is_none(),
            "a project body must not borrow a same-name builtin reference"
        );
        let local_reference = read_skill_content(
            &handle,
            &project_workspace,
            "workflow",
            Some("local.md"),
            &cancel,
        )
        .await
        .expect("local reference")
        .expect("local reference document");
        assert_eq!(local_reference.content, "local reference");

        let builtin_reference = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            "workflow",
            Some("references/responseStyle.md"),
            &cancel,
        )
        .await
        .expect("builtin reference")
        .expect("builtin reference document");
        assert_eq!(builtin_reference.scope, "builtin");
    }

    #[tokio::test]
    async fn oversized_project_instructions_are_bounded() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let cancel = CancellationToken::new();
        let project_directory = tempfile::tempdir().expect("project directory");
        let project_path = project_directory.path().join("project");
        std::fs::create_dir_all(&project_path).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(
                project_path.clone(),
                "Instructions",
            ))
            .await
            .expect("create project");
        let project_id = handle
            .state()
            .project
            .as_ref()
            .map(|project| project.id)
            .expect("project");
        let project_workspace =
            WorkspaceId::parse(&format!("project-{project_id}")).expect("workspace id");
        std::fs::write(project_path.join("AGENTS.md"), "Keep answers short.")
            .expect("instructions");
        let catalog = AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let resources = catalog
            .load(project_workspace.clone(), cancel.clone())
            .await
            .expect("load resources");
        assert_eq!(resources.instructions, "Keep answers short.");

        let oversized = "x".repeat(MAX_PROJECT_INSTRUCTIONS_BYTES as usize + 1);
        std::fs::write(project_path.join("AGENTS.md"), oversized).expect("oversized instructions");
        let resources = catalog
            .load(project_workspace, cancel)
            .await
            .expect("load resources");
        assert_eq!(
            resources.instructions.len(),
            MAX_PROJECT_INSTRUCTIONS_BYTES as usize
        );
        assert!(
            resources
                .instructions
                .chars()
                .all(|character| character == 'x')
        );
    }
}

#[cfg(all(test, feature = "test-support"))]
mod plugin_tests {
    use std::sync::Arc;

    use super::*;
    use crate::plugin_assistant::app_tests::{manifest, v1_4_package};
    use crate::test_support::TestAppHarness;
    use crate::AssistantContribution;

    #[tokio::test]
    async fn plugin_skills_list_read_by_uri_reject_escapes_and_follow_switches() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let manifest_toml = manifest(
            "example.skills",
            "Skills Plugin",
            "1.0.0",
            "",
            "skills = true\n",
        );
        let plugin_skill: &[u8] =
            b"---\nname: plugin-only\ndescription: Plugin skill.\n---\n\n# Plugin skill\n";
        let shared_skill: &[u8] =
            b"---\nname: shared\ndescription: Plugin shared.\n---\n\n# Plugin shared\n";
        let builtin_override: &[u8] =
            b"---\nname: template-authoring\ndescription: Plugin override.\n---\n\n# Plugin override\n";
        let reference_file: &[u8] = b"reference note\n";
        let installed = harness
            .install_plugin_package(v1_4_package(
                &manifest_toml,
                &[
                    ("skills/plugin-only/SKILL.md", plugin_skill),
                    ("skills/plugin-only/references/note.md", reference_file),
                    ("skills/shared/SKILL.md", shared_skill),
                    ("skills/template-authoring/SKILL.md", builtin_override),
                ],
            ))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let user_skill = harness.data_directory().join("user/skills/shared");
        std::fs::create_dir_all(&user_skill).expect("user skill dir");
        std::fs::write(
            user_skill.join("SKILL.md"),
            "---\nname: shared\ndescription: User shared.\n---\n\n# User shared\n",
        )
        .expect("user skill");

        let catalog = AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let resources = catalog
            .load(WorkspaceId::new(), cancel.clone())
            .await
            .expect("load resources");
        let plugin_only = resources
            .skills
            .iter()
            .find(|skill| skill.name == "plugin-only")
            .expect("plugin skill");
        assert_eq!(plugin_only.description, "Plugin skill.");
        assert_eq!(
            plugin_only.location,
            format!("plugin://{}/skills/plugin-only/SKILL.md", plugin.as_str())
        );
        assert_eq!(
            plugin_only.source,
            ResourceSource::Plugin {
                id: plugin.as_str().to_owned(),
                name: "Skills Plugin".to_owned(),
                version: "1.0.0".to_owned(),
                package_digest: installed.digest().to_hex(),
                sha256: sha256_hex(plugin_skill),
            }
        );
        assert_eq!(
            resources
                .skills
                .iter()
                .filter(|skill| skill.name == "shared")
                .count(),
            1
        );
        let shared = resources
            .skills
            .iter()
            .find(|skill| skill.name == "shared")
            .expect("shared skill");
        assert_eq!(shared.source, ResourceSource::User);
        assert_eq!(shared.description, "User shared.");
        let template = resources
            .skills
            .iter()
            .find(|skill| skill.name == "template-authoring")
            .expect("builtin template skill");
        assert_eq!(template.source, ResourceSource::Builtin);

        let by_name = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            "plugin-only",
            None,
            &cancel,
        )
        .await
        .expect("read by name")
        .expect("plugin skill document");
        assert_eq!(by_name.scope, "plugin");
        assert_eq!(by_name.name, "plugin-only");
        assert_eq!(
            by_name.location,
            format!("plugin://{}/skills/plugin-only/SKILL.md", plugin.as_str())
        );
        assert!(by_name.content.contains("# Plugin skill"));
        let by_uri = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            &by_name.location,
            None,
            &cancel,
        )
        .await
        .expect("read by uri")
        .expect("plugin uri document");
        assert_eq!(by_uri.content, by_name.content);
        assert_eq!(by_uri.location, by_name.location);
        let referenced = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            "plugin-only",
            Some("references/note.md"),
            &cancel,
        )
        .await
        .expect("read reference")
        .expect("reference document");
        assert_eq!(referenced.content, "reference note\n");
        assert_eq!(referenced.scope, "plugin");
        assert_eq!(
            referenced.location,
            format!(
                "plugin://{}/skills/plugin-only/references/note.md",
                plugin.as_str()
            )
        );

        for uri in [
            format!("plugin://{}/skills/../i18n/en.json", plugin.as_str()),
            format!(
                "plugin://{}/skills/plugin-only/../../../../secret.txt",
                plugin.as_str()
            ),
            format!("plugin://{}/skills//etc/passwd", plugin.as_str()),
            "plugin://unknown.plugin/skills/plugin-only/SKILL.md".to_owned(),
        ] {
            let rejected = read_skill_content(
                &handle,
                &WorkspaceId::new(),
                &uri,
                None,
                &cancel,
            )
            .await
            .expect("escape read");
            assert!(rejected.is_none(), "uri should be rejected: {uri}");
        }
        let escaped_reference = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            "plugin-only",
            Some("../../shared/SKILL.md"),
            &cancel,
        )
        .await
        .expect("escape reference");
        assert!(escaped_reference.is_none());

        handle
            .set_plugin_assistant_contribution(
                &plugin,
                AssistantContribution::Skills,
                false,
            )
            .await
            .expect("disable skills");
        let resources = catalog
            .load(WorkspaceId::new(), cancel.clone())
            .await
            .expect("load after disable");
        assert!(
            !resources
                .skills
                .iter()
                .any(|skill| skill.name == "plugin-only")
        );
        let hidden_by_name = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            "plugin-only",
            None,
            &cancel,
        )
        .await
        .expect("hidden by name");
        assert!(hidden_by_name.is_none());
        let hidden_by_uri = read_skill_content(
            &handle,
            &WorkspaceId::new(),
            &by_name.location,
            None,
            &cancel,
        )
        .await
        .expect("hidden by uri");
        assert!(hidden_by_uri.is_none());
        harness.shutdown().await.expect("shutdown");
    }

    #[test]
    fn plugin_skill_path_resolution_rejects_symlink_escape() {
        let root = tempfile::tempdir().expect("root");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::create_dir_all(root.path().join("skills/inside")).expect("inside");
        std::fs::write(root.path().join("skills/inside/SKILL.md"), "inside").expect("skill");
        std::fs::write(outside.path().join("secret.md"), "secret").expect("secret");
        assert_eq!(
            resolve_plugin_path(
                root.path(),
                &[
                    "skills".to_owned(),
                    "inside".to_owned(),
                    "SKILL.md".to_owned(),
                ],
            ),
            Some(
                std::fs::canonicalize(root.path().join("skills/inside/SKILL.md"))
                    .expect("canonical")
            )
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outside.path().join("secret.md"),
                root.path().join("skills/inside/escape.md"),
            )
            .expect("symlink");
            assert!(
                resolve_plugin_path(
                    root.path(),
                    &[
                        "skills".to_owned(),
                        "inside".to_owned(),
                        "escape.md".to_owned(),
                    ],
                )
                .is_none()
            );
        }
    }

    #[tokio::test]
    async fn plugin_skill_precedence_follows_extension_order() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let first_manifest = manifest(
            "example.skills-a",
            "Skills A",
            "1.0.0",
            "",
            "short_name = \"a\"\nskills = true\n",
        );
        let second_manifest = manifest(
            "example.skills-b",
            "Skills B",
            "1.0.0",
            "",
            "short_name = \"b\"\nskills = true\n",
        );
        let first_skill: &[u8] =
            b"---\nname: duplicate\ndescription: First plugin.\n---\n\n# First\n";
        let second_skill: &[u8] =
            b"---\nname: duplicate\ndescription: Second plugin.\n---\n\n# Second\n";
        let first = harness
            .install_plugin_package(v1_4_package(
                &first_manifest,
                &[("skills/duplicate/SKILL.md", first_skill)],
            ))
            .await
            .expect("first");
        let second = harness
            .install_plugin_package(v1_4_package(
                &second_manifest,
                &[("skills/duplicate/SKILL.md", second_skill)],
            ))
            .await
            .expect("second");
        let catalog = AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let resources = catalog
            .load(WorkspaceId::new(), cancel.clone())
            .await
            .expect("load resources");
        let duplicate = resources
            .skills
            .iter()
            .find(|skill| skill.name == "duplicate")
            .expect("duplicate skill");
        assert_eq!(
            duplicate.source,
            ResourceSource::Plugin {
                id: first.plugin().as_str().to_owned(),
                name: "Skills A".to_owned(),
                version: "1.0.0".to_owned(),
                package_digest: first.digest().to_hex(),
                sha256: sha256_hex(first_skill),
            }
        );
        assert_eq!(duplicate.description, "First plugin.");
        assert_eq!(
            resources
                .skills
                .iter()
                .filter(|skill| skill.name == "duplicate")
                .count(),
            1
        );
        handle
            .set_plugin_assistant_order(vec![
                second.plugin().clone(),
                first.plugin().clone(),
            ])
            .await
            .expect("reorder");
        let resources = catalog
            .load(WorkspaceId::new(), cancel)
            .await
            .expect("load resources");
        let duplicate = resources
            .skills
            .iter()
            .find(|skill| skill.name == "duplicate")
            .expect("duplicate skill");
        assert_eq!(
            duplicate.source,
            ResourceSource::Plugin {
                id: second.plugin().as_str().to_owned(),
                name: "Skills B".to_owned(),
                version: "1.0.0".to_owned(),
                package_digest: second.digest().to_hex(),
                sha256: sha256_hex(second_skill),
            }
        );
        assert_eq!(duplicate.description, "Second plugin.");
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn plugin_skills_respect_content_selection() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let manifest_toml = manifest(
            "example.selection-skills",
            "Selection Skills Plugin",
            "1.0.0",
            "",
            "skills = true\n",
        );
        let alpha_skill: &[u8] =
            b"---\nname: alpha\ndescription: Alpha skill.\n---\n\n# Alpha\n";
        let beta_skill: &[u8] = b"---\nname: beta\ndescription: Beta skill.\n---\n\n# Beta\n";
        let alpha_reference: &[u8] = b"alpha reference\n";
        let installed = harness
            .install_plugin_package(v1_4_package(
                &manifest_toml,
                &[
                    ("skills/alpha/SKILL.md", alpha_skill),
                    ("skills/alpha/references/note.md", alpha_reference),
                    ("skills/beta/SKILL.md", beta_skill),
                ],
            ))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let catalog = AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let workspace = WorkspaceId::new();

        let resources = catalog
            .load(workspace.clone(), cancel.clone())
            .await
            .expect("load resources");
        assert!(resources.skills.iter().any(|skill| skill.name == "alpha"));
        assert!(resources.skills.iter().any(|skill| skill.name == "beta"));
        let alpha_location = format!("plugin://{}/skills/alpha/SKILL.md", plugin.as_str());
        let beta_location = format!("plugin://{}/skills/beta/SKILL.md", plugin.as_str());
        assert!(
            read_skill_content(&handle, &workspace, "alpha", None, &cancel)
                .await
                .expect("default alpha")
                .is_some()
        );
        assert!(
            read_skill_content(&handle, &workspace, "beta", None, &cancel)
                .await
                .expect("default beta")
                .is_some()
        );

        handle
            .0
            .plugins
            .state_mut()
            .plugins
            .get_mut(&plugin)
            .expect("plugin")
            .content_selection = Some(plugins::ContentSelection {
                skills: vec!["alpha".to_owned()],
                ..Default::default()
            });

        let resources = catalog
            .load(workspace.clone(), cancel.clone())
            .await
            .expect("load filtered resources");
        assert!(resources.skills.iter().any(|skill| skill.name == "alpha"));
        assert!(!resources.skills.iter().any(|skill| skill.name == "beta"));
        let alpha = read_skill_content(&handle, &workspace, "alpha", None, &cancel)
            .await
            .expect("selected alpha")
            .expect("selected alpha document");
        assert!(alpha.content.contains("# Alpha"));
        let alpha_reference_document = read_skill_content(
            &handle,
            &workspace,
            "alpha",
            Some("references/note.md"),
            &cancel,
        )
        .await
        .expect("selected alpha reference")
        .expect("selected alpha reference document");
        assert_eq!(alpha_reference_document.content, "alpha reference\n");
        let alpha_by_uri = read_skill_content(&handle, &workspace, &alpha_location, None, &cancel)
            .await
            .expect("selected alpha uri")
            .expect("selected alpha uri document");
        assert_eq!(alpha_by_uri.content, alpha.content);
        assert!(
            read_skill_content(&handle, &workspace, "beta", None, &cancel)
                .await
                .expect("hidden beta")
                .is_none()
        );
        assert!(
            read_skill_content(&handle, &workspace, &beta_location, None, &cancel)
                .await
                .expect("hidden beta uri")
                .is_none()
        );
        harness.shutdown().await.expect("shutdown");
    }
}
