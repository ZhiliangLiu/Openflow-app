use std::collections::HashSet;
use std::sync::Weak;

use agent::{AgentError, PromptResources, SkillCatalog, SkillEntry, WorkspaceId};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot};

use crate::builtin_assets::{
    BuiltinSkillCategory, builtin_skills, find_builtin_skill, find_builtin_skill_reference,
    is_protocol_skill,
};
use crate::{AppHandle, PortFuture, Shared};

const PROJECT_INSTRUCTIONS_PATHS: [&str; 3] =
    [".agents/AGENTS.md", ".agent/AGENTS.md", "AGENTS.md"];
const PROJECT_SKILLS_ROOTS: [&str; 2] = [".agents/skills", ".agent/skills"];
const GLOBAL_SKILLS_ROOT: &str = "skills";
const GLOBAL_AGENTS_PATHS: [&str; 1] = ["AGENTS.md"];
const MAX_SKILL_BYTES: u64 = 256 * 1024;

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
                        &mut seen_skills,
                        &mut resources.skills,
                        &cancel,
                    )
                    .await?;
                }
            }
            if let Some(user_dir) = handle.0.user_directory.as_deref()
                && let Ok(user_root) = WorkspaceRoot::open(user_dir).await
            {
                let user_ws = Workspace::new(user_root);
                if let Some(text) = read_first_text(&user_ws, &GLOBAL_AGENTS_PATHS, &cancel).await?
                {
                    resources.global_instructions = text;
                }
                collect_skills(
                    &user_ws,
                    GLOBAL_SKILLS_ROOT,
                    &mut seen_skills,
                    &mut resources.skills,
                    &cancel,
                )
                .await?;
            }
            if let Ok(data_root) = WorkspaceRoot::open(&handle.0.data_directory).await {
                let data_ws = Workspace::new(data_root);
                if resources.global_instructions.is_empty() {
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
                            "personalization document unavailable"
                        ),
                    }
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
                            "personalization document unavailable"
                        ),
                    }
                }
                collect_skills(
                    &data_ws,
                    GLOBAL_SKILLS_ROOT,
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
                    });
                }
            }
            Ok(resources)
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
    let relative_target = match reference.map(str::trim).filter(|value| !value.is_empty()) {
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
    if let Some(project_ws) = project_workspace_for_id(handle, workspace_id) {
        for root in PROJECT_SKILLS_ROOTS {
            if let Some(document) = read_skill_from_workspace(
                &project_ws,
                root,
                name,
                &relative_target,
                "project",
                cancel,
            )
            .await?
            {
                return Ok(Some(document));
            }
        }
    }
    if let Some(user_dir) = handle.0.user_directory.as_deref()
        && let Ok(user_root) = WorkspaceRoot::open(user_dir).await
    {
        let user_ws = Workspace::new(user_root);
        if let Some(document) = read_skill_from_workspace(
            &user_ws,
            GLOBAL_SKILLS_ROOT,
            name,
            &relative_target,
            "global",
            cancel,
        )
        .await?
        {
            return Ok(Some(document));
        }
    }
    if let Ok(data_root) = WorkspaceRoot::open(&handle.0.data_directory).await {
        let data_ws = Workspace::new(data_root);
        if let Some(document) = read_skill_from_workspace(
            &data_ws,
            GLOBAL_SKILLS_ROOT,
            name,
            &relative_target,
            "global",
            cancel,
        )
        .await?
        {
            return Ok(Some(document));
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
    Ok(None)
}

async fn read_skill_from_workspace(
    workspace: &Workspace,
    root_path: &str,
    name: &str,
    relative_target: &str,
    scope: &'static str,
    cancel: &CancellationToken,
) -> Result<Option<ResolvedSkillDocument>, AgentError> {
    let Ok(root) = WorkspacePath::parse(root_path) else {
        return Ok(None);
    };
    let mut entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => return Ok(None),
        Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
        Err(error) => {
            logging::debug!(error = %error, "skill directory unavailable");
            return Ok(None);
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
                logging::debug!(error = %error, "skill file unavailable");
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
        if folder_name.is_empty()
            || parse_skill(&folder_name, skill_file.as_str(), &skill_text).name != name
        {
            continue;
        }
        if relative_target == "SKILL.md" {
            return Ok(Some(ResolvedSkillDocument {
                name: name.to_owned(),
                scope,
                location: skill_file.as_str().to_owned(),
                content: skill_text,
            }));
        }
        let candidate = format!("{}/{relative_target}", entry.path().as_str());
        let Ok(path) = WorkspacePath::parse(&candidate) else {
            continue;
        };
        return match workspace.read_limited(&path, MAX_SKILL_BYTES, cancel).await {
            Ok(content) => Ok(String::from_utf8(content.into_parts().0)
                .ok()
                .map(|content| ResolvedSkillDocument {
                    name: name.to_owned(),
                    scope,
                    location: candidate,
                    content,
                })),
            Err(WorkspaceError::Cancelled) => Err(AgentError::Cancelled),
            Err(error) => {
                logging::debug!(error = %error, "skill reference unavailable");
                Ok(None)
            }
        };
    }
    Ok(None)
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
        match workspace.read(&path, cancel).await {
            Ok(content) => {
                let (bytes, _) = content.into_parts();
                if let Ok(text) = String::from_utf8(bytes) {
                    return Ok(Some(text));
                }
            }
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => logging::debug!(error = %error, "instructions file unavailable"),
        }
    }
    Ok(None)
}

async fn collect_skills(
    workspace: &Workspace,
    root_path: &str,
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
            logging::debug!(error = %error, "skill directory unavailable");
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
                logging::debug!(error = %error, "skill file unavailable");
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
        let parsed = parse_skill(&folder_name, skill_file.as_str(), &text);
        if is_protocol_skill(&parsed.name) {
            continue;
        }
        if seen.insert(parsed.name.clone()) {
            skills.push(parsed);
        }
    }
    Ok(())
}

fn parse_skill(folder_name: &str, location: &str, content: &str) -> SkillEntry {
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
    }
}
