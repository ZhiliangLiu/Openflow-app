use std::collections::HashSet;
use std::path::PathBuf;

use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::adapters::file_manager;
use crate::builtin_assets::{builtin_templates, find_builtin_template};
use crate::platform_entry::absolute_path;
use crate::{AppError, AppHandle, app_error};

const PROJECT_TEMPLATE_ROOTS: [&str; 2] = [".agents/templates", ".openflow/templates"];
const GLOBAL_TEMPLATES_ROOT: &str = "templates";
const MAX_TEMPLATE_ENTRIES: usize = 500;
const MAX_TEMPLATE_BYTES: u64 = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateKind {
    Drafting,
    Fragment,
}

impl TemplateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drafting => "drafting",
            Self::Fragment => "fragment",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "drafting" => Some(Self::Drafting),
            "fragment" => Some(Self::Fragment),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateScope {
    Project,
    Global,
    Builtin,
}

impl TemplateScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Global => "global",
            Self::Builtin => "builtin",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEntry {
    id: String,
    display_name: String,
    kind: TemplateKind,
    description: String,
    scope: TemplateScope,
    location: String,
}

impl TemplateEntry {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn kind(&self) -> TemplateKind {
        self.kind
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn scope(&self) -> TemplateScope {
        self.scope
    }

    pub fn location(&self) -> &str {
        &self.location
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateDocument {
    entry: TemplateEntry,
    body: String,
}

impl TemplateDocument {
    pub fn entry(&self) -> &TemplateEntry {
        &self.entry
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

impl AppHandle {
    pub async fn list_templates(&self) -> Result<Vec<TemplateEntry>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.list_templates_in_runtime().await })
            .await
    }

    pub async fn read_template(&self, id: &str) -> Result<TemplateDocument, AppError> {
        let handle = self.clone();
        let id = id.to_owned();
        self.on_runtime(async move { handle.read_template_in_runtime(&id).await })
            .await
    }

    pub async fn copy_template_to_global(&self, id: &str) -> Result<TemplateEntry, AppError> {
        let handle = self.clone();
        let id = id.to_owned();
        self.on_runtime(async move { handle.copy_template_to_global_in_runtime(&id).await })
            .await
    }

    pub async fn open_template_in_editor(&self, id: &str) -> Result<TemplateEntry, AppError> {
        let handle = self.clone();
        let id = id.to_owned();
        self.on_runtime(async move { handle.open_template_in_editor_in_runtime(&id).await })
            .await
    }

    pub async fn reveal_template(&self, id: &str) -> Result<(), AppError> {
        let handle = self.clone();
        let id = id.to_owned();
        self.on_runtime(async move { handle.reveal_template_in_runtime(&id).await })
            .await
    }

    pub(crate) async fn list_templates_in_runtime(&self) -> Result<Vec<TemplateEntry>, AppError> {
        let project_workspace = {
            let state = self.state();
            state
                .project
                .as_ref()
                .map(|project| project.workspace.clone())
        };
        let cancel = CancellationToken::new();
        let mut seen = HashSet::new();
        let mut templates = Vec::new();
        if let Some(project_ws) = project_workspace {
            for root in PROJECT_TEMPLATE_ROOTS {
                collect_templates(
                    &project_ws,
                    root,
                    TemplateScope::Project,
                    &mut seen,
                    &mut templates,
                    &cancel,
                )
                .await?;
            }
        }
        if let Some(user_dir) = self.0.user_directory.as_deref()
            && let Ok(root) = WorkspaceRoot::open(user_dir).await
        {
            let user_ws = Workspace::new(root);
            collect_templates(
                &user_ws,
                GLOBAL_TEMPLATES_ROOT,
                TemplateScope::Global,
                &mut seen,
                &mut templates,
                &cancel,
            )
            .await?;
        }
        for builtin in builtin_templates() {
            if seen.insert(builtin.id.to_owned()) {
                templates.push(TemplateEntry {
                    id: builtin.id.to_owned(),
                    display_name: builtin.display_name.to_owned(),
                    kind: builtin.kind,
                    description: builtin.description.to_owned(),
                    scope: TemplateScope::Builtin,
                    location: format!("builtin://templates/{}.md", builtin.id),
                });
            }
        }
        templates.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(templates)
    }

    pub(crate) async fn read_template_in_runtime(
        &self,
        id: &str,
    ) -> Result<TemplateDocument, AppError> {
        let normalized = normalize_template_id(id).ok_or_else(|| app_error("app.invalid_path"))?;
        let cancel = CancellationToken::new();
        let project_workspace = {
            let state = self.state();
            state
                .project
                .as_ref()
                .map(|project| project.workspace.clone())
        };
        if let Some(project_ws) = project_workspace {
            for root in PROJECT_TEMPLATE_ROOTS {
                if let Some(document) = read_template_from_workspace(
                    &project_ws,
                    root,
                    &normalized,
                    TemplateScope::Project,
                    &cancel,
                )
                .await?
                {
                    return Ok(document);
                }
            }
        }
        if let Some(user_dir) = self.0.user_directory.as_deref()
            && let Ok(root) = WorkspaceRoot::open(user_dir).await
        {
            let user_ws = Workspace::new(root);
            if let Some(document) = read_template_from_workspace(
                &user_ws,
                GLOBAL_TEMPLATES_ROOT,
                &normalized,
                TemplateScope::Global,
                &cancel,
            )
            .await?
            {
                return Ok(document);
            }
        }
        let Some(builtin) = find_builtin_template(&normalized) else {
            return Err(app_error("app.not_found"));
        };
        let (_, body) = parse_template_document(builtin.id, builtin.content);
        Ok(TemplateDocument {
            entry: TemplateEntry {
                id: builtin.id.to_owned(),
                display_name: builtin.display_name.to_owned(),
                kind: builtin.kind,
                description: builtin.description.to_owned(),
                scope: TemplateScope::Builtin,
                location: format!("builtin://templates/{}.md", builtin.id),
            },
            body,
        })
    }

    async fn copy_template_to_global_in_runtime(
        &self,
        id: &str,
    ) -> Result<TemplateEntry, AppError> {
        let normalized = normalize_template_id(id).ok_or_else(|| app_error("app.invalid_path"))?;
        let Some(builtin) = find_builtin_template(&normalized) else {
            return Err(app_error("app.not_found"));
        };
        let user_dir = self
            .0
            .user_directory
            .as_deref()
            .ok_or_else(|| app_error("app.lock_directory_unavailable"))?;
        let root = WorkspaceRoot::open_or_create(user_dir).await?;
        let user_ws = Workspace::new(root);
        let target_text = format!("{GLOBAL_TEMPLATES_ROOT}/{normalized}.md");
        let target = WorkspacePath::parse(&target_text)?;
        ensure_parent_directories(&user_ws, &target).await?;
        user_ws
            .write(&target, builtin.content.as_bytes(), WriteMode::CreateNew)
            .await?;
        Ok(TemplateEntry {
            id: builtin.id.to_owned(),
            display_name: builtin.display_name.to_owned(),
            kind: builtin.kind,
            description: builtin.description.to_owned(),
            scope: TemplateScope::Global,
            location: target_text,
        })
    }

    async fn resolve_template_file_path(&self, entry: &TemplateEntry) -> Result<PathBuf, AppError> {
        let relative = WorkspacePath::parse(entry.location())?;
        match entry.scope() {
            TemplateScope::Project => {
                let state = self.state();
                let project = state.project()?;
                Ok(absolute_path(project.root.path(), &relative))
            }
            TemplateScope::Global => {
                let user_dir = self
                    .0
                    .user_directory
                    .as_deref()
                    .ok_or_else(|| app_error("app.lock_directory_unavailable"))?;
                Ok(absolute_path(user_dir, &relative))
            }
            TemplateScope::Builtin => Err(app_error("app.invalid_path")),
        }
    }

    async fn open_template_in_editor_in_runtime(
        &self,
        id: &str,
    ) -> Result<TemplateEntry, AppError> {
        let document = self.read_template_in_runtime(id).await?;
        let entry = match document.entry().scope() {
            TemplateScope::Builtin => match self.copy_template_to_global_in_runtime(id).await {
                Ok(copied) => copied,
                Err(error) if error.code().as_str() == "workspace.already_exists" => {
                    self.read_template_in_runtime(id).await?.entry().clone()
                }
                Err(error) => return Err(error),
            },
            TemplateScope::Global | TemplateScope::Project => document.entry().clone(),
        };
        let path = self.resolve_template_file_path(&entry).await?;
        let port = self.0.ports.file_manager().cloned();
        let manager = port.ok_or_else(|| app_error("app.port_unavailable"))?;
        manager.open(path).await?;
        Ok(entry)
    }

    async fn reveal_template_in_runtime(&self, id: &str) -> Result<(), AppError> {
        let document = self.read_template_in_runtime(id).await?;
        let path = self.resolve_template_file_path(document.entry()).await?;
        let port = self.0.ports.file_manager().cloned();
        file_manager::reveal(port.as_ref(), path).await
    }
}

async fn ensure_parent_directories(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<(), AppError> {
    let segments: Vec<&str> = path.as_str().split('/').collect();
    if segments.len() <= 1 {
        return Ok(());
    }
    let mut current = String::new();
    for segment in &segments[..segments.len() - 1] {
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(segment);
        let dir_path = WorkspacePath::parse(&current)?;
        match workspace.create_directory(&dir_path).await {
            Ok(()) | Err(WorkspaceError::AlreadyExists) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

async fn collect_templates(
    workspace: &Workspace,
    root_path: &str,
    scope: TemplateScope,
    seen: &mut HashSet<String>,
    templates: &mut Vec<TemplateEntry>,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let Ok(root) = WorkspacePath::parse(root_path) else {
        return Ok(());
    };
    let mut stack = vec![root];
    let mut scanned = 0usize;
    while let Some(directory) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let mut entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => {
                logging::debug!(error = %error, "app.template_directory_unavailable");
                continue;
            }
        };
        entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
        for entry in entries {
            if scanned >= MAX_TEMPLATE_ENTRIES {
                return Ok(());
            }
            scanned += 1;
            if entry.entry_type() == EntryType::Directory {
                stack.push(entry.path().clone());
                continue;
            }
            let relative = entry
                .path()
                .as_str()
                .strip_prefix(root_path)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or_default();
            let Some(id) = template_id_from_relative_path(relative) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            let bytes = match workspace
                .read_limited(entry.path(), MAX_TEMPLATE_BYTES, cancel)
                .await
            {
                Ok(content) => content.into_parts().0,
                Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                Err(error) => {
                    logging::debug!(error = %error, "app.template_file_unavailable");
                    continue;
                }
            };
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let (meta, _) = parse_template_document(&id, &text);
            if seen.insert(id.clone()) {
                templates.push(TemplateEntry {
                    id,
                    display_name: meta.display_name,
                    kind: meta.kind,
                    description: meta.description,
                    scope,
                    location: entry.path().as_str().to_owned(),
                });
            }
        }
    }
    Ok(())
}

async fn read_template_from_workspace(
    workspace: &Workspace,
    root_path: &str,
    id: &str,
    scope: TemplateScope,
    cancel: &CancellationToken,
) -> Result<Option<TemplateDocument>, AppError> {
    for extension in ["md", "txt"] {
        let candidate = format!("{root_path}/{id}.{extension}");
        let Ok(path) = WorkspacePath::parse(&candidate) else {
            continue;
        };
        match workspace
            .read_limited(&path, MAX_TEMPLATE_BYTES, cancel)
            .await
        {
            Ok(content) => {
                let Ok(text) = String::from_utf8(content.into_parts().0) else {
                    continue;
                };
                let (meta, body) = parse_template_document(id, &text);
                return Ok(Some(TemplateDocument {
                    entry: TemplateEntry {
                        id: id.to_owned(),
                        display_name: meta.display_name,
                        kind: meta.kind,
                        description: meta.description,
                        scope,
                        location: candidate,
                    },
                    body,
                }));
            }
            Err(WorkspaceError::NotFound) => {}
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => {
                logging::debug!(error = %error, "app.template_read_unavailable");
            }
        }
    }
    Ok(None)
}

fn normalize_template_id(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .strip_prefix("template:")
        .unwrap_or(raw.trim())
        .trim_matches('/');
    if trimmed.is_empty() || trimmed.len() > 160 {
        return None;
    }
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        if !segment
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        {
            return None;
        }
    }
    Some(trimmed.to_owned())
}

fn template_id_from_relative_path(relative: &str) -> Option<String> {
    let stripped = relative
        .strip_suffix(".md")
        .or_else(|| relative.strip_suffix(".txt"))?;
    normalize_template_id(stripped)
}

struct ParsedTemplateMeta {
    display_name: String,
    kind: TemplateKind,
    description: String,
}

fn parse_template_document(id: &str, content: &str) -> (ParsedTemplateMeta, String) {
    let default_name = id.rsplit('/').next().unwrap_or(id).to_owned();
    let mut display_name = default_name;
    let mut kind = TemplateKind::Drafting;
    let mut description = String::new();
    let trimmed = content.trim_start_matches('\u{feff}');
    let mut offset = 0usize;
    let mut found_frontmatter = false;
    if let Some(first_end) = trimmed.find('\n') {
        let first_line = trimmed[..first_end].trim_end_matches('\r');
        if first_line == "---" {
            let mut cursor = first_end + 1;
            let mut frontmatter_lines = Vec::new();
            while cursor <= trimmed.len() {
                let remaining = &trimmed[cursor..];
                let (line, advance) = match remaining.find('\n') {
                    Some(index) => (&remaining[..index], index + 1),
                    None => (remaining, remaining.len()),
                };
                let clean = line.trim_end_matches('\r');
                cursor += advance;
                if clean == "---" {
                    offset = cursor;
                    found_frontmatter = true;
                    break;
                }
                frontmatter_lines.push(clean);
                if advance == 0 {
                    break;
                }
            }
            if found_frontmatter {
                for line in frontmatter_lines {
                    let Some((raw_key, raw_value)) = line.split_once(':') else {
                        continue;
                    };
                    let key = raw_key.trim();
                    let value = raw_value.trim().trim_matches('"').trim_matches('\'');
                    match key {
                        "name" | "displayName" | "display_name" if !value.is_empty() => {
                            display_name = value.to_owned();
                        }
                        "kind" => {
                            if let Some(parsed) = TemplateKind::parse(value) {
                                kind = parsed;
                            }
                        }
                        "description" => {
                            description = value.to_owned();
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let body = if found_frontmatter {
        trimmed[offset..].trim().to_owned()
    } else {
        trimmed.trim().to_owned()
    };
    if !found_frontmatter && !body.contains('{') {
        kind = TemplateKind::Fragment;
    }
    (
        ParsedTemplateMeta {
            display_name,
            kind,
            description,
        },
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_template_strips_frontmatter_and_reads_kind() {
        let raw = "---\nname: Front portrait\nkind: fragment\ndescription: Clean front view.\n---\nSoft front lighting.\n";
        let (meta, body) = parse_template_document("portrait/front-closeup", raw);
        assert_eq!(meta.display_name, "Front portrait");
        assert_eq!(meta.kind, TemplateKind::Fragment);
        assert_eq!(meta.description, "Clean front view.");
        assert_eq!(body, "Soft front lighting.");
    }

    #[test]
    fn normalize_template_id_rejects_traversal() {
        assert_eq!(
            normalize_template_id("template:character/profile").as_deref(),
            Some("character/profile")
        );
        assert!(normalize_template_id("../secret").is_none());
        assert!(normalize_template_id("character/../secret").is_none());
        assert!(normalize_template_id("").is_none());
    }
}
