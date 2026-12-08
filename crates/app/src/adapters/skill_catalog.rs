use std::collections::HashSet;
use std::sync::Weak;

use agent::{AgentError, PromptResources, SkillCatalog, SkillEntry, WorkspaceId};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot};

use crate::{AppHandle, PortFuture, Shared};

const PROJECT_INSTRUCTIONS_PATHS: [&str; 2] = [".agent/AGENTS.md", "AGENTS.md"];
const PROJECT_SKILLS_ROOT: &str = ".agent/skills";
const GLOBAL_SKILLS_ROOT: &str = "skills";

pub(crate) struct AppSkillCatalog {
    handle: Weak<Shared>,
}

impl AppSkillCatalog {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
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
            let project_workspace = {
                let state = handle.state();
                state.project.as_ref().and_then(|project| {
                    let expected = format!("project-{}", project.id);
                    if workspace.as_str() == expected {
                        Some(project.workspace.clone())
                    } else {
                        None
                    }
                })
            };
            let mut resources = PromptResources {
                platform: std::env::consts::OS.to_owned(),
                time_zone: "UTC".to_owned(),
                ..PromptResources::default()
            };
            let mut seen_skills = HashSet::new();
            if let Some(project_ws) = project_workspace {
                if let Some(text) =
                    read_first_text(&project_ws, &PROJECT_INSTRUCTIONS_PATHS, &cancel).await?
                {
                    resources.instructions = text;
                }
                collect_skills(
                    &project_ws,
                    PROJECT_SKILLS_ROOT,
                    &mut seen_skills,
                    &mut resources.skills,
                    &cancel,
                )
                .await?;
            }
            if let Ok(data_root) = WorkspaceRoot::open(&handle.0.data_directory).await {
                let data_ws = Workspace::new(data_root);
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
            Ok(resources)
        })
    }
}

fn memory_enabled(handle: &AppHandle) -> bool {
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
            Err(_) => {}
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
        Err(_) => return Ok(()),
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
        let bytes = match workspace.read(&skill_file, cancel).await {
            Ok(content) => content.into_parts().0,
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(_) => continue,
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
