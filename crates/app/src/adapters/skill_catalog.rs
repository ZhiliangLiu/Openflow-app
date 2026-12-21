use std::collections::HashSet;
use std::sync::Weak;

use agent::{AgentError, PromptResources, ResourceSource, SkillCatalog, SkillEntry, WorkspaceId};
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath};

use crate::builtin_assets::{
    BuiltinSkillCategory, builtin_skills, find_builtin_skill, find_builtin_skill_reference,
    is_protocol_skill,
};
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
    Ok(None)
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
