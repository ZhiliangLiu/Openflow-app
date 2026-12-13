use std::sync::Weak;

use agent::{
    AgentError, MemoryEntry, MemoryScope, MemoryStore, MemorySummary, MemoryWrite, WorkspaceId,
};
use chrono::Utc;
use types::CancellationToken;
use workspace::{
    EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions,
};

use crate::{AppHandle, PortFuture, Shared};

const GLOBAL_MEMORY_DIR: &str = "memories/entries";
const PROJECT_MEMORY_DIR: &str = ".openflow/memories";
const FRONTMATTER_DELIMITER: &str = "---";
const MAX_MEMORY_ID_LENGTH: usize = 96;
const MAX_MEMORY_ENTRY_BYTES: u64 = 256 * 1024;
const MAX_MEMORY_HEADER_BYTES: u64 = 8 * 1024;

pub(crate) struct AppMemoryStore {
    handle: Weak<Shared>,
}

impl AppMemoryStore {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }

    async fn resolve_target(
        &self,
        workspace: &WorkspaceId,
        scope: MemoryScope,
    ) -> Result<Option<(Workspace, &'static str)>, AgentError> {
        let Some(handle) = self.handle.upgrade().map(AppHandle) else {
            return Err(AgentError::Cancelled);
        };
        match scope {
            MemoryScope::Global => {
                if !crate::adapters::skill_catalog::memory_enabled(&handle) {
                    return Ok(None);
                }
                let Ok(root) = WorkspaceRoot::open(&handle.0.data_directory).await else {
                    return Ok(None);
                };
                Ok(Some((Workspace::new(root), GLOBAL_MEMORY_DIR)))
            }
            MemoryScope::Project => {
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
                Ok(project_workspace.map(|project_ws| (project_ws, PROJECT_MEMORY_DIR)))
            }
        }
    }
}

impl MemoryStore for AppMemoryStore {
    fn list(
        &self,
        workspace: WorkspaceId,
        scope: Option<MemoryScope>,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<MemorySummary>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let scopes = match scope {
                Some(single) => vec![single],
                None => vec![MemoryScope::Project, MemoryScope::Global],
            };
            let mut summaries = Vec::new();
            for current_scope in scopes {
                let Some((target_workspace, directory)) =
                    self.resolve_target(&workspace, current_scope).await?
                else {
                    continue;
                };
                let entries =
                    list_summaries(&target_workspace, directory, current_scope, &cancel).await?;
                for entry in entries {
                    summaries.push(entry);
                }
            }
            Ok(summaries)
        })
    }

    fn get(
        &self,
        workspace: WorkspaceId,
        scope: MemoryScope,
        id: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Option<MemoryEntry>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some((target_workspace, directory)) =
                self.resolve_target(&workspace, scope).await?
            else {
                return Ok(None);
            };
            let path = entry_path(directory, &id)?;
            read_entry(&target_workspace, &path, scope, &id, &cancel).await
        })
    }

    fn save(
        &self,
        workspace: WorkspaceId,
        write: MemoryWrite,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<MemoryEntry, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some((target_workspace, directory)) =
                self.resolve_target(&workspace, write.scope).await?
            else {
                return Err(AgentError::SessionStoreIo);
            };
            let directory_path =
                WorkspacePath::parse(directory).map_err(|_| AgentError::SessionStoreIo)?;
            let updated_at = Utc::now().to_rfc3339();
            let mut entry = MemoryEntry::new(
                write.scope,
                write.id.clone(),
                write.title,
                write.summary,
                write.content,
            );
            entry.tags = write.tags;
            entry.updated_at = updated_at;
            entry.location = format!("{directory}/{}.md", entry.id);
            let encoded = encode_markdown(&entry)?;
            if encoded.len() as u64 > MAX_MEMORY_ENTRY_BYTES {
                return Err(AgentError::InvalidCommand("memory_size".to_owned()));
            }
            let path = entry_path(directory, &entry.id)?;
            target_workspace
                .create_directory(&directory_path)
                .await
                .map_err(map_workspace_error)?;
            let mode = match write.expected_version.as_deref() {
                None => WriteMode::CreateNew,
                Some(expected) => {
                    let content = match target_workspace
                        .read_limited(&path, MAX_MEMORY_ENTRY_BYTES, &cancel)
                        .await
                    {
                        Ok(content) => content,
                        Err(WorkspaceError::NotFound) => {
                            return Err(AgentError::SessionWriteConflict);
                        }
                        Err(error) => return Err(map_workspace_error(error)),
                    };
                    let (_, revision) = content.into_parts();
                    if revision.as_str() != expected {
                        return Err(AgentError::SessionWriteConflict);
                    }
                    WriteMode::Overwrite {
                        expected: Some(revision),
                    }
                }
            };
            let revision = target_workspace
                .write_with_options(
                    &path,
                    encoded.as_bytes(),
                    mode,
                    WriteOptions::default().with_cancel(cancel.clone()),
                )
                .await
                .map_err(map_workspace_error)?;
            entry.version = revision.as_str().to_owned();
            Ok(entry)
        })
    }

    fn delete(
        &self,
        workspace: WorkspaceId,
        scope: MemoryScope,
        id: String,
        expected_version: String,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<bool, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some((target_workspace, directory)) =
                self.resolve_target(&workspace, scope).await?
            else {
                return Ok(false);
            };
            let path = entry_path(directory, &id)?;
            let target = match target_workspace.prepare_deletion(&path, false).await {
                Ok(target) => target,
                Err(WorkspaceError::NotFound) => return Ok(false),
                Err(error) => return Err(map_workspace_error(error)),
            };
            let digest = match target_workspace
                .digest_file_checked(&path, None, &cancel)
                .await
            {
                Ok(digest) => digest,
                Err(WorkspaceError::NotFound) => return Ok(false),
                Err(error) => return Err(map_workspace_error(error)),
            };
            let current = digest.revision().ok_or(AgentError::SessionWriteConflict)?;
            if current.as_str() != expected_version.as_str() {
                return Err(AgentError::SessionWriteConflict);
            }
            match target_workspace.remove(target.confirmed_by_user()).await {
                Ok(()) => Ok(true),
                Err(WorkspaceError::NotFound) => Ok(false),
                Err(error) => Err(map_workspace_error(error)),
            }
        })
    }

    fn search(
        &self,
        workspace: WorkspaceId,
        query: String,
        scope: Option<MemoryScope>,
        limit: usize,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<MemorySummary>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let tokens: Vec<String> = query
                .split_whitespace()
                .map(|part| part.to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect();
            if tokens.is_empty() {
                return Ok(Vec::new());
            }
            let scopes = match scope {
                Some(single) => vec![single],
                None => vec![MemoryScope::Project, MemoryScope::Global],
            };
            let mut scored: Vec<(usize, MemorySummary)> = Vec::new();
            for current_scope in scopes {
                let Some((target_workspace, directory)) =
                    self.resolve_target(&workspace, current_scope).await?
                else {
                    continue;
                };
                let entries =
                    list_entries(&target_workspace, directory, current_scope, &cancel).await?;
                for entry in entries {
                    let score = score_entry(&entry, &tokens);
                    if score > 0 {
                        scored.push((score, summary_from_entry(&entry)));
                    }
                }
            }
            scored.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then_with(|| right.1.updated_at.cmp(&left.1.updated_at))
                    .then_with(|| left.1.id.cmp(&right.1.id))
            });
            Ok(scored
                .into_iter()
                .take(limit)
                .map(|(_, summary)| summary)
                .collect())
        })
    }
}

fn entry_path(directory: &str, id: &str) -> Result<WorkspacePath, AgentError> {
    let valid = !id.is_empty()
        && id.len() <= MAX_MEMORY_ID_LENGTH
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });
    if !valid {
        return Err(AgentError::InvalidCommand("memory_id".to_owned()));
    }
    WorkspacePath::parse(&format!("{directory}/{id}.md"))
        .map_err(|_| AgentError::InvalidCommand("memory_id".to_owned()))
}

fn map_workspace_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            AgentError::SessionWriteConflict
        }
        WorkspaceError::NotFound => AgentError::SessionNotFound,
        _ => AgentError::SessionStoreIo,
    }
}

async fn list_summaries(
    target_workspace: &Workspace,
    directory: &str,
    scope: MemoryScope,
    cancel: &CancellationToken,
) -> Result<Vec<MemorySummary>, AgentError> {
    let path = WorkspacePath::parse(directory).map_err(|_| AgentError::SessionStoreIo)?;
    let listing = match target_workspace.list(&path).await {
        Ok(listing) => listing,
        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(map_workspace_error(error)),
    };
    let mut summaries = Vec::new();
    for item in listing {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if item.entry_type() != EntryType::File {
            continue;
        }
        let file_name = item.path().as_str().rsplit('/').next().unwrap_or_default();
        let Some(id) = file_name.strip_suffix(".md") else {
            continue;
        };
        if entry_path(directory, id).is_err() {
            continue;
        }
        match read_entry_summary(target_workspace, item.path(), scope, id, cancel).await {
            Ok(Some(summary)) => summaries.push(summary),
            Ok(None) => {}
            Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => {
                logging::warn!(
                    error.code = error.code(),
                    memory_id = id,
                    "app.skipping_unreadable_memory_entry"
                );
            }
        }
    }
    Ok(summaries)
}

async fn read_entry_summary(
    target_workspace: &Workspace,
    path: &WorkspacePath,
    scope: MemoryScope,
    id: &str,
    cancel: &CancellationToken,
) -> Result<Option<MemorySummary>, AgentError> {
    let bytes = match target_workspace
        .read_range(path, 0..MAX_MEMORY_HEADER_BYTES, cancel)
        .await
    {
        Ok(bytes) => bytes,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(map_workspace_error(error)),
    };
    let text = String::from_utf8_lossy(&bytes);
    Ok(Some(decode_summary(scope, id, &text)))
}

fn decode_summary(scope: MemoryScope, id: &str, text: &str) -> MemorySummary {
    let normalized = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut title = id.to_owned();
    let mut summary = String::new();
    let mut updated_at = String::new();
    let mut lines = normalized.lines();
    if lines
        .next()
        .is_some_and(|line| line.trim() == FRONTMATTER_DELIMITER)
    {
        let mut closed = false;
        for line in lines.by_ref() {
            if line.trim() == FRONTMATTER_DELIMITER {
                closed = true;
                break;
            }
            if let Some(raw) = line.strip_prefix("title:") {
                title = parse_header_string(raw.trim());
            } else if let Some(raw) = line.strip_prefix("summary:") {
                summary = parse_header_string(raw.trim());
            } else if let Some(raw) = line.strip_prefix("updated_at:") {
                updated_at = parse_header_string(raw.trim());
            }
        }
        if !closed {
            title = id.to_owned();
            summary.clear();
            updated_at.clear();
        }
    }
    let mut entry = MemorySummary::new(scope, id.to_owned(), title, summary);
    entry.updated_at = updated_at;
    entry
}

async fn list_entries(
    target_workspace: &Workspace,
    directory: &str,
    scope: MemoryScope,
    cancel: &CancellationToken,
) -> Result<Vec<MemoryEntry>, AgentError> {
    let path = WorkspacePath::parse(directory).map_err(|_| AgentError::SessionStoreIo)?;
    let listing = match target_workspace.list(&path).await {
        Ok(listing) => listing,
        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(map_workspace_error(error)),
    };
    let mut entries = Vec::new();
    for item in listing {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if item.entry_type() != EntryType::File {
            continue;
        }
        let file_name = item.path().as_str().rsplit('/').next().unwrap_or_default();
        let Some(id) = file_name.strip_suffix(".md") else {
            continue;
        };
        if entry_path(directory, id).is_err() {
            continue;
        }
        match read_entry(target_workspace, item.path(), scope, id, cancel).await {
            Ok(Some(entry)) => entries.push(entry),
            Ok(None) => {}
            Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
            Err(error) => {
                logging::warn!(
                    error.code = error.code(),
                    memory_id = id,
                    "app.skipping_unreadable_memory_entry"
                );
            }
        }
    }
    Ok(entries)
}

async fn read_entry(
    target_workspace: &Workspace,
    path: &WorkspacePath,
    scope: MemoryScope,
    id: &str,
    cancel: &CancellationToken,
) -> Result<Option<MemoryEntry>, AgentError> {
    let content = match target_workspace
        .read_limited(path, MAX_MEMORY_ENTRY_BYTES, cancel)
        .await
    {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(map_workspace_error(error)),
    };
    let (bytes, revision) = content.into_parts();
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    let mut entry = decode_markdown(scope, id, &text);
    entry.version = revision.as_str().to_owned();
    entry.location = path.as_str().to_owned();
    Ok(Some(entry))
}

fn summary_from_entry(entry: &MemoryEntry) -> MemorySummary {
    let mut summary = MemorySummary::new(
        entry.scope,
        entry.id.clone(),
        entry.title.clone(),
        entry.summary.clone(),
    );
    summary.updated_at = entry.updated_at.clone();
    summary
}

fn score_entry(entry: &MemoryEntry, tokens: &[String]) -> usize {
    let title = entry.title.to_ascii_lowercase();
    let summary = entry.summary.to_ascii_lowercase();
    let content = entry.content.to_ascii_lowercase();
    let tags: Vec<String> = entry
        .tags
        .iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect();
    let mut score = 0usize;
    for token in tokens {
        if title.contains(token) {
            score += 4;
        }
        if tags.iter().any(|tag| tag.contains(token)) {
            score += 3;
        }
        if summary.contains(token) {
            score += 2;
        }
        if content.contains(token) {
            score += 1;
        }
    }
    score
}

fn encode_markdown(entry: &MemoryEntry) -> Result<String, AgentError> {
    let title = serde_json::to_string(&entry.title).map_err(|_| AgentError::SessionStoreIo)?;
    let summary = serde_json::to_string(&entry.summary).map_err(|_| AgentError::SessionStoreIo)?;
    let tags = serde_json::to_string(&entry.tags).map_err(|_| AgentError::SessionStoreIo)?;
    let updated_at =
        serde_json::to_string(&entry.updated_at).map_err(|_| AgentError::SessionStoreIo)?;
    Ok(format!(
        "{FRONTMATTER_DELIMITER}\ntitle: {title}\nsummary: {summary}\ntags: {tags}\nupdated_at: {updated_at}\n{FRONTMATTER_DELIMITER}\n{}\n",
        entry.content.trim_end()
    ))
}

fn decode_markdown(scope: MemoryScope, id: &str, text: &str) -> MemoryEntry {
    let normalized = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = normalized.lines();
    let mut title = id.to_owned();
    let mut summary = String::new();
    let mut tags = Vec::new();
    let mut updated_at = String::new();
    let mut body = normalized.trim().to_owned();
    if lines
        .next()
        .is_some_and(|line| line.trim() == FRONTMATTER_DELIMITER)
    {
        let mut collected = Vec::new();
        let mut closed = false;
        for line in lines.by_ref() {
            if line.trim() == FRONTMATTER_DELIMITER {
                closed = true;
                break;
            }
            collected.push(line);
        }
        if closed {
            for line in collected {
                if let Some(raw) = line.strip_prefix("title:") {
                    title = parse_header_string(raw.trim());
                } else if let Some(raw) = line.strip_prefix("summary:") {
                    summary = parse_header_string(raw.trim());
                } else if let Some(raw) = line.strip_prefix("updated_at:") {
                    updated_at = parse_header_string(raw.trim());
                } else if let Some(raw) = line.strip_prefix("tags:")
                    && let Ok(parsed) = serde_json::from_str::<Vec<String>>(raw.trim())
                {
                    tags = parsed;
                }
            }
            body = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
        }
    }
    let mut entry = MemoryEntry::new(scope, id.to_owned(), title, summary, body);
    entry.tags = tags;
    entry.updated_at = updated_at;
    entry
}

fn parse_header_string(raw: &str) -> String {
    serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_memory_round_trips_frontmatter_and_body() {
        let mut entry = MemoryEntry::new(
            MemoryScope::Project,
            "character-linxiao",
            "Lin Xiao Rules",
            "Keep hair silver and sword bronze",
            "Line 1\nLine 2: with colon",
        );
        entry.tags = vec!["character".to_owned(), "continuity".to_owned()];
        entry.updated_at = "2026-12-10T12:00:00Z".to_owned();
        let encoded = encode_markdown(&entry).expect("encode");
        let decoded = decode_markdown(MemoryScope::Project, "character-linxiao", &encoded);
        assert_eq!(decoded, entry);
    }

    #[test]
    fn markdown_frontmatter_escapes_delimiter_like_values() {
        let mut entry = MemoryEntry::new(
            MemoryScope::Global,
            "tone",
            "Title \"quoted\"\n---",
            "Summary with: colon\nand newline",
            "Body\n---\nkept",
        );
        entry.updated_at = "2026-12-10T12:00:00Z".to_owned();
        let encoded = encode_markdown(&entry).expect("encode");
        let decoded = decode_markdown(MemoryScope::Global, "tone", &encoded);
        assert_eq!(decoded, entry);
    }

    #[test]
    fn entry_path_rejects_parent_and_nested_ids() {
        assert!(entry_path(PROJECT_MEMORY_DIR, "../escape").is_err());
        assert!(entry_path(PROJECT_MEMORY_DIR, "nested/id").is_err());
        assert!(entry_path(GLOBAL_MEMORY_DIR, "..").is_err());
        assert!(entry_path(GLOBAL_MEMORY_DIR, "trailing.").is_err());
        assert!(entry_path(GLOBAL_MEMORY_DIR, &"a".repeat(MAX_MEMORY_ID_LENGTH + 1)).is_err());
    }

    #[test]
    fn plain_markdown_without_frontmatter_falls_back_to_body() {
        let decoded = decode_markdown(MemoryScope::Project, "notes", "plain body\n");
        assert_eq!(decoded.title, "notes");
        assert_eq!(decoded.summary, "");
        assert_eq!(decoded.content, "plain body");
    }
}

#[cfg(all(test, feature = "test-support"))]
mod workspace_tests {
    use std::sync::Arc;

    use super::*;
    use crate::NewSemanticProject;
    use crate::test_support::TestAppHarness;

    #[tokio::test]
    async fn global_and_project_memories_round_trip_through_workspace() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let store = AppMemoryStore::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let global_workspace = WorkspaceId::new();

        store
            .save(
                global_workspace.clone(),
                MemoryWrite::new(
                    MemoryScope::Global,
                    "tone",
                    "Global Tone",
                    "Prefer concise lines",
                    "Keep sentences short.",
                ),
                cancel.clone(),
            )
            .await
            .expect("save global");
        let global_path = harness.data_directory().join("memories/entries/tone.md");
        let encoded = std::fs::read_to_string(&global_path).expect("global file");
        assert!(encoded.starts_with("---\n"));
        let loaded = store
            .get(
                global_workspace.clone(),
                MemoryScope::Global,
                "tone".to_owned(),
                cancel.clone(),
            )
            .await
            .expect("get global")
            .expect("global entry");
        assert_eq!(loaded.content, "Keep sentences short.");
        let found = store
            .search(
                global_workspace.clone(),
                "concise".to_owned(),
                Some(MemoryScope::Global),
                5,
                cancel.clone(),
            )
            .await
            .expect("search global");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "tone");
        let version = loaded.version.clone();
        assert!(!version.is_empty());
        assert_eq!(loaded.location, "memories/entries/tone.md");
        assert!(
            store
                .delete(
                    global_workspace,
                    MemoryScope::Global,
                    "tone".to_owned(),
                    version,
                    cancel.clone(),
                )
                .await
                .expect("delete global")
        );
        assert!(!global_path.exists());

        let project_directory = tempfile::tempdir().expect("project directory");
        let project_path = project_directory.path().join("project");
        std::fs::create_dir_all(&project_path).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(project_path.clone(), "Memory"))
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
        store
            .save(
                project_workspace.clone(),
                MemoryWrite::new(
                    MemoryScope::Project,
                    "hero",
                    "Hero Rules",
                    "Bronze pendant",
                    "The protagonist always wears a bronze pendant.",
                ),
                cancel.clone(),
            )
            .await
            .expect("save project");
        let project_path = project_path.join(".openflow/memories/hero.md");
        let encoded = std::fs::read_to_string(&project_path).expect("project file");
        assert!(encoded.contains("Hero Rules"));
        let listed = store
            .list(project_workspace, None, cancel)
            .await
            .expect("list memories");
        assert!(listed.iter().any(|summary| summary.id == "hero"));
    }

    #[tokio::test]
    async fn save_rejects_entries_exceeding_max_memory_entry_bytes() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let store = AppMemoryStore::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let global_workspace = WorkspaceId::new();
        let oversized = "x".repeat(MAX_MEMORY_ENTRY_BYTES as usize + 1);

        let result = store
            .save(
                global_workspace,
                MemoryWrite::new(
                    MemoryScope::Global,
                    "oversized",
                    "Too Big",
                    "Exceeds limit",
                    oversized,
                ),
                cancel,
            )
            .await;
        assert_eq!(
            result.err(),
            Some(AgentError::InvalidCommand("memory_size".to_owned()))
        );
        assert!(
            !harness
                .data_directory()
                .join("memories/entries/oversized.md")
                .exists()
        );
    }

    #[tokio::test]
    async fn save_creates_exclusively_and_rejects_stale_or_missing_versions() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let store = AppMemoryStore::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let workspace = WorkspaceId::new();
        let create = || {
            MemoryWrite::new(
                MemoryScope::Global,
                "tone",
                "Global Tone",
                "Prefer concise lines",
                "Keep sentences short.",
            )
        };

        let created = store
            .save(workspace.clone(), create(), cancel.clone())
            .await
            .expect("create");
        assert!(!created.version.is_empty());

        let duplicate = store
            .save(workspace.clone(), create(), cancel.clone())
            .await;
        assert_eq!(duplicate.err(), Some(AgentError::SessionWriteConflict));

        let stale = store
            .save(
                workspace.clone(),
                create().with_expected_version("stale-version"),
                cancel.clone(),
            )
            .await;
        assert_eq!(stale.err(), Some(AgentError::SessionWriteConflict));

        let mut update = create();
        update.content = "Updated body.".to_owned();
        update.expected_version = Some(created.version.clone());
        let updated = store
            .save(workspace.clone(), update, cancel.clone())
            .await
            .expect("update");
        assert_eq!(updated.content, "Updated body.");
        assert_ne!(updated.version, created.version);

        let deleted = store
            .delete(
                workspace,
                MemoryScope::Global,
                "tone".to_owned(),
                created.version,
                cancel,
            )
            .await;
        assert_eq!(deleted.err(), Some(AgentError::SessionWriteConflict));
        assert!(
            harness
                .data_directory()
                .join("memories/entries/tone.md")
                .exists(),
            "a stale delete must not remove the entry"
        );
    }

    #[tokio::test]
    async fn list_reads_only_frontmatter_headers() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let store = AppMemoryStore::new(Arc::downgrade(&handle.0));
        let cancel = CancellationToken::new();
        let workspace = WorkspaceId::new();
        let entries = harness.data_directory().join("memories/entries");
        std::fs::create_dir_all(&entries).expect("entries");
        let body = "b".repeat(MAX_MEMORY_ENTRY_BYTES as usize + 1024);
        std::fs::write(
            entries.join("large.md"),
            format!(
                "---\ntitle: \"Large Entry\"\nsummary: \"Header summary\"\ntags: []\nupdated_at: \"2026-12-10T12:00:00Z\"\n---\n{body}\n"
            ),
        )
        .expect("large entry");

        let listed = store
            .list(workspace, None, cancel)
            .await
            .expect("list memories");
        let summary = listed
            .iter()
            .find(|summary| summary.id == "large")
            .expect("large summary");
        assert_eq!(summary.title, "Large Entry");
        assert_eq!(summary.summary, "Header summary");
        assert_eq!(summary.updated_at, "2026-12-10T12:00:00Z");
    }
}
