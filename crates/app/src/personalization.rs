use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::*;

const MAX_CHARACTERS: usize = 20_000;
const MAX_BYTES: u64 = MAX_CHARACTERS as u64 * 4 + 3;
const AGENTS_DOCUMENT_PATH: &str = "AGENTS.md";
const MEMORY_DOCUMENT_PATH: &str = "memories/memory.md";
const GLOBAL_MEMORY_ENTRIES_PATH: &str = "memories/entries";

impl AppHandle {
    pub async fn personalization_document(
        &self,
        target: PersonalizationDocument,
    ) -> Result<PersonalizationSnapshot, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let _guard = handle.0.personalization_lock.lock().await;
            read_personalization(&handle, target, &CancellationToken::new()).await
        })
        .await
    }

    pub async fn save_personalization_document(
        &self,
        target: PersonalizationDocument,
        expected: &PersonalizationRevision,
        text: String,
    ) -> Result<PersonalizationSnapshot, AppError> {
        let handle = self.clone();
        let expected = expected.clone();
        self.on_runtime(async move {
            handle
                .save_personalization_document_in_runtime(target, &expected, text)
                .await
        })
        .await
    }

    async fn save_personalization_document_in_runtime(
        &self,
        target: PersonalizationDocument,
        expected: &PersonalizationRevision,
        text: String,
    ) -> Result<PersonalizationSnapshot, AppError> {
        let _guard = self.0.personalization_lock.lock().await;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
        if text.chars().count() > MAX_CHARACTERS {
            return Err(app_error("app.document_too_large"));
        }
        let (workspace, path) = personalization_workspace(self, target).await?;
        if target == PersonalizationDocument::Memory {
            let memories = WorkspacePath::parse("memories")?;
            workspace.create_directory(&memories).await?;
        }
        if target == PersonalizationDocument::Agents
            && expected.file().is_none()
            && read_legacy_agents_text(self, &CancellationToken::new())
                .await?
                .is_some()
        {
            return Err(app_error("app.conflict"));
        }
        let mode = match expected.file() {
            Some(revision) => WriteMode::Overwrite {
                expected: Some(revision.clone()),
            },
            None => WriteMode::CreateNew,
        };
        let revision = workspace
            .write(&path, text.as_bytes(), mode)
            .await
            .map_err(|error| match error {
                WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
                    app_error("app.conflict")
                }
                other => other.into(),
            })?;
        logging::info!(
            target = target_label(target),
            exists = true,
            "app.personalization_document_updated"
        );
        Ok(PersonalizationSnapshot {
            target,
            content: text,
            revision: PersonalizationRevision {
                file: Some(revision),
            },
            exists: true,
        })
    }

    pub async fn delete_local_memory(&self) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.delete_local_memory_in_runtime().await })
            .await
    }

    async fn delete_local_memory_in_runtime(&self) -> Result<(), AppError> {
        let _guard = self.0.personalization_lock.lock().await;
        let root = self.data_root().await?;
        let workspace = Workspace::new(root);
        let document_path = WorkspacePath::parse(MEMORY_DOCUMENT_PATH)?;
        let document_deleted = delete_file_if_present(&workspace, &document_path).await?;
        let entries_path = WorkspacePath::parse(GLOBAL_MEMORY_ENTRIES_PATH)?;
        let mut entries_deleted = 0usize;
        match workspace.list(&entries_path).await {
            Ok(listing) => {
                for item in listing {
                    if item.entry_type() != EntryType::File {
                        continue;
                    }
                    let file_name = item.path().as_str().rsplit('/').next().unwrap_or_default();
                    if !file_name.ends_with(".md") {
                        continue;
                    }
                    if delete_file_if_present(&workspace, item.path()).await? {
                        entries_deleted += 1;
                    }
                }
            }
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {}
            Err(error) => return Err(error.into()),
        }
        logging::info!(
            target = "memory",
            document_deleted,
            entries_deleted,
            "app.personalization_memory_deleted"
        );
        Ok(())
    }
}

pub(crate) async fn read_personalization_for_prompt(
    handle: &AppHandle,
    target: PersonalizationDocument,
) -> Result<Option<String>, AppError> {
    let _guard = handle.0.personalization_lock.lock().await;
    let snapshot = read_personalization(handle, target, &CancellationToken::new()).await?;
    if snapshot.exists() && !snapshot.content().trim().is_empty() {
        Ok(Some(snapshot.content().to_owned()))
    } else {
        Ok(None)
    }
}

async fn read_personalization(
    handle: &AppHandle,
    target: PersonalizationDocument,
    cancel: &CancellationToken,
) -> Result<PersonalizationSnapshot, AppError> {
    let (workspace, path) = personalization_workspace(handle, target).await?;
    match read_limited_retrying_busy(&workspace, &path, cancel).await {
        Ok(content) => snapshot_from_content(target, content),
        Err(WorkspaceError::NotFound) => {
            if target == PersonalizationDocument::Agents
                && let Some(snapshot) =
                    migrate_legacy_agents(handle, &workspace, &path, cancel).await?
            {
                return Ok(snapshot);
            }
            Ok(missing_snapshot(target))
        }
        Err(WorkspaceError::FileTooLarge) => Err(app_error("app.document_too_large")),
        Err(error) => Err(error.into()),
    }
}

fn missing_snapshot(target: PersonalizationDocument) -> PersonalizationSnapshot {
    PersonalizationSnapshot {
        target,
        content: String::new(),
        revision: PersonalizationRevision::missing(),
        exists: false,
    }
}

fn snapshot_from_content(
    target: PersonalizationDocument,
    content: workspace::FileContent,
) -> Result<PersonalizationSnapshot, AppError> {
    let (bytes, revision) = content.into_parts();
    let text = String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    if text.chars().count() > MAX_CHARACTERS {
        return Err(app_error("app.document_too_large"));
    }
    Ok(PersonalizationSnapshot {
        target,
        content: text,
        revision: PersonalizationRevision {
            file: Some(revision),
        },
        exists: true,
    })
}

async fn migrate_legacy_agents(
    handle: &AppHandle,
    canonical: &Workspace,
    canonical_path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<PersonalizationSnapshot>, AppError> {
    let Some(legacy_text) = read_legacy_agents_text(handle, cancel).await? else {
        return Ok(None);
    };
    match canonical
        .write(canonical_path, legacy_text.as_bytes(), WriteMode::CreateNew)
        .await
    {
        Ok(revision) => {
            logging::info!(
                target = "agents",
                state = "migrated",
                "app.personalization_document_migrated"
            );
            Ok(Some(PersonalizationSnapshot {
                target: PersonalizationDocument::Agents,
                content: legacy_text,
                revision: PersonalizationRevision {
                    file: Some(revision),
                },
                exists: true,
            }))
        }
        Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => {
            let content = match read_limited_retrying_busy(canonical, canonical_path, cancel).await
            {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            snapshot_from_content(PersonalizationDocument::Agents, content).map(Some)
        }
        Err(error) => Err(error.into()),
    }
}

async fn read_legacy_agents_text(
    handle: &AppHandle,
    cancel: &CancellationToken,
) -> Result<Option<String>, AppError> {
    let Some(user_directory) = handle.0.user_directory.as_deref() else {
        return Ok(None);
    };
    if user_directory == handle.0.data_directory.as_path() {
        return Ok(None);
    }
    let root = handle.data_root().await?;
    let workspace = Workspace::new(root);
    let path = WorkspacePath::parse(AGENTS_DOCUMENT_PATH)?;
    let content = match read_limited_retrying_busy(&workspace, &path, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(WorkspaceError::FileTooLarge) => {
            logging::warn!(
                "error.code" = "app.document_too_large",
                target = "agents",
                state = "too_large",
                "app.legacy_personalization_document_skipped"
            );
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let (bytes, _) = content.into_parts();
    let Ok(text) = String::from_utf8(bytes) else {
        logging::warn!(
            "error.code" = "app.invalid_utf8",
            target = "agents",
            state = "invalid_utf8",
            "app.legacy_personalization_document_skipped"
        );
        return Ok(None);
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    if text.chars().count() > MAX_CHARACTERS {
        logging::warn!(
            "error.code" = "app.document_too_large",
            target = "agents",
            state = "too_large",
            "app.legacy_personalization_document_skipped"
        );
        return Ok(None);
    }
    Ok(Some(text))
}

async fn delete_file_if_present(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<bool, AppError> {
    let target = match workspace.prepare_deletion(path, false).await {
        Ok(target) => target,
        Err(WorkspaceError::NotFound) => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    match workspace.remove(target.confirmed_by_user()).await {
        Ok(()) => Ok(true),
        Err(WorkspaceError::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

const BUSY_RETRY_LIMIT: usize = 12;
const BUSY_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(20);

async fn read_limited_retrying_busy(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<workspace::FileContent, WorkspaceError> {
    let mut attempt = 0;
    loop {
        match workspace.read_limited(path, MAX_BYTES, cancel).await {
            Err(WorkspaceError::Busy) if attempt < BUSY_RETRY_LIMIT => {
                attempt += 1;
                tokio::time::sleep(BUSY_RETRY_DELAY).await;
            }
            result => return result,
        }
    }
}

async fn personalization_workspace(
    handle: &AppHandle,
    target: PersonalizationDocument,
) -> Result<(Workspace, WorkspacePath), AppError> {
    let root = match target {
        PersonalizationDocument::Agents => match handle.user_root().await {
            Some(root) => root,
            None => match handle.0.user_directory.as_deref() {
                Some(user_directory) => {
                    let root = WorkspaceRoot::open_or_create(user_directory).await?;
                    handle.0.user_root.get_or_init(|| root.clone());
                    root
                }
                None => handle.data_root().await?,
            },
        },
        PersonalizationDocument::Memory => handle.data_root().await?,
    };
    let workspace = Workspace::new(root);
    let path = WorkspacePath::parse(personalization_path(target))?;
    Ok((workspace, path))
}

fn personalization_path(target: PersonalizationDocument) -> &'static str {
    match target {
        PersonalizationDocument::Agents => AGENTS_DOCUMENT_PATH,
        PersonalizationDocument::Memory => MEMORY_DOCUMENT_PATH,
    }
}

fn target_label(target: PersonalizationDocument) -> &'static str {
    match target {
        PersonalizationDocument::Agents => "agents",
        PersonalizationDocument::Memory => "memory",
    }
}
