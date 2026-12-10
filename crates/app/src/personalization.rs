use types::CancellationToken;
use workspace::{Workspace, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::*;

const MAX_CHARACTERS: usize = 20_000;
const MAX_BYTES: u64 = MAX_CHARACTERS as u64 * 4 + 3;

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
            "personalization document updated"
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
        let (workspace, path) =
            personalization_workspace(self, PersonalizationDocument::Memory).await?;
        match workspace.stat(&path).await {
            Ok(None) | Err(WorkspaceError::NotFound) => {
                logging::info!(
                    target = "memory",
                    exists = false,
                    "personalization document deleted"
                );
                return Ok(());
            }
            Err(error) => return Err(error.into()),
            Ok(Some(_)) => {}
        }
        let target = workspace.prepare_deletion(&path, false).await?;
        workspace.remove(target.confirmed_by_user()).await?;
        logging::info!(
            target = "memory",
            exists = false,
            "personalization document deleted"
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
    let content = match read_limited_retrying_busy(&workspace, &path, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => {
            return Ok(PersonalizationSnapshot {
                target,
                content: String::new(),
                revision: PersonalizationRevision::missing(),
                exists: false,
            });
        }
        Err(WorkspaceError::FileTooLarge) => {
            return Err(app_error("app.document_too_large"));
        }
        Err(error) => return Err(error.into()),
    };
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
    let root = WorkspaceRoot::open(&handle.0.data_directory).await?;
    let workspace = Workspace::new(root);
    let path = WorkspacePath::parse(personalization_path(target))?;
    Ok((workspace, path))
}

fn personalization_path(target: PersonalizationDocument) -> &'static str {
    match target {
        PersonalizationDocument::Agents => "AGENTS.md",
        PersonalizationDocument::Memory => "memories/memory.md",
    }
}

fn target_label(target: PersonalizationDocument) -> &'static str {
    match target {
        PersonalizationDocument::Agents => "agents",
        PersonalizationDocument::Memory => "memory",
    }
}
