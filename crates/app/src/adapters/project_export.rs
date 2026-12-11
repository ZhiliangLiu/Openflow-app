use std::path::PathBuf;

use crate::*;
use types::CancellationToken;
use workspace::{ExportOptions, WriteMode, WriteOptions};

const MAX_SAVE_BYTES: u64 = 1024 * 1024 * 1024;

struct SaveDestination {
    parent: PathBuf,
    file_name: WorkspacePath,
}

pub(crate) fn validate_target(target: &SaveTarget) -> Result<(), AppError> {
    prepare_target(target).map(|_| ())
}

fn prepare_target(target: &SaveTarget) -> Result<SaveDestination, AppError> {
    let value = target.path();
    if !value.is_absolute() {
        return Err(app_error("app.invalid_path"));
    }
    let file_name = value
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| app_error("app.invalid_file_name"))?;
    super::dialogs::validate_file_name(file_name)?;
    let parent = value
        .parent()
        .ok_or_else(|| app_error("app.invalid_path"))?;
    Ok(SaveDestination {
        parent: parent.to_path_buf(),
        file_name: WorkspacePath::parse(file_name).map_err(AppError::from)?,
    })
}

pub(crate) async fn export(
    workspace: &Workspace,
    target: &SaveTarget,
    cancel: CancellationToken,
) -> Result<ProjectExport, AppError> {
    let destination = prepare_target(target)?;
    let root = WorkspaceRoot::open(&destination.parent).await?;
    let summary = workspace
        .export_project_archive(
            &root,
            &destination.file_name,
            ExportOptions::new().with_overwrite(true),
            &cancel,
        )
        .await?;
    Ok(ProjectExport { summary })
}

pub(crate) async fn save_as(
    workspace: &Workspace,
    path: &WorkspacePath,
    target: &SaveTarget,
    cancel: CancellationToken,
) -> Result<(), AppError> {
    let content = workspace
        .read_limited(path, MAX_SAVE_BYTES, &cancel)
        .await?;
    let (bytes, _) = content.into_parts();
    save_bytes_as(&bytes, target, cancel).await
}

pub(crate) async fn save_bytes_as(
    bytes: &[u8],
    target: &SaveTarget,
    cancel: CancellationToken,
) -> Result<(), AppError> {
    let destination = prepare_target(target)?;
    let root = WorkspaceRoot::open(&destination.parent).await?;
    let target_workspace = Workspace::new(root);
    target_workspace
        .write_with_options(
            &destination.file_name,
            bytes,
            WriteMode::Overwrite { expected: None },
            WriteOptions::default().with_cancel(cancel),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    async fn workspace(root: &std::path::Path) -> Workspace {
        Workspace::new(WorkspaceRoot::open(root).await.expect("workspace root"))
    }

    #[test]
    fn validates_save_target_names() {
        let root = tempfile::tempdir().expect("root");
        validate_target(&SaveTarget::new(root.path().join("project.zip"))).expect("valid target");
        for name in ["bad:name.zip", "bad\\name.zip", ".zip.", " "] {
            let error = validate_target(&SaveTarget::new(root.path().join(name)))
                .expect_err("invalid target");
            assert_eq!(error.code().as_str(), "app.invalid_file_name");
        }
        assert_eq!(
            validate_target(&SaveTarget::new(PathBuf::from("relative.zip")))
                .expect_err("relative target")
                .code()
                .as_str(),
            "app.invalid_path"
        );
    }

    #[tokio::test]
    async fn exports_the_project_archive_and_saves_a_single_file() {
        let project = tempfile::tempdir().expect("project");
        fs::write(project.path().join("notes.txt"), b"hello").expect("notes");
        let output = tempfile::tempdir().expect("output");
        let source = workspace(project.path()).await;
        let export = output.path().join("project.zip");
        let result = export_to(&source, &export).await;
        assert!(result.summary().entries() >= 1);
        assert!(fs::metadata(&export).expect("archive metadata").len() > 0);
        let replaced = export_to(&source, &export).await;
        assert!(replaced.summary().archive_bytes() > 0);

        let saved = output.path().join("saved.txt");
        save_as(
            &source,
            &WorkspacePath::parse("notes.txt").expect("path"),
            &SaveTarget::new(saved.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("saved copy");
        assert_eq!(fs::read(saved).expect("saved bytes"), b"hello");
    }

    #[tokio::test]
    async fn cancelled_export_reports_cancellation() {
        let project = tempfile::tempdir().expect("project");
        fs::write(project.path().join("notes.txt"), b"hello").expect("notes");
        let output = tempfile::tempdir().expect("output");
        let source = workspace(project.path()).await;
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = export(
            &source,
            &SaveTarget::new(output.path().join("project.zip")),
            cancel,
        )
        .await
        .err()
        .expect("cancelled");
        assert_eq!(error.code().as_str(), "workspace.cancelled");
    }

    async fn export_to(workspace: &Workspace, path: &std::path::Path) -> ProjectExport {
        export(
            workspace,
            &SaveTarget::new(path.to_path_buf()),
            CancellationToken::new(),
        )
        .await
        .expect("exported")
    }
}
