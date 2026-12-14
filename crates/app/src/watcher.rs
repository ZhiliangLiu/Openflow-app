use super::*;

pub(super) async fn watch_project(
    shared: Weak<Shared>,
    project_id: u64,
    mut watcher: workspace::WorkspaceWatcher,
) {
    while let Some(change) = watcher.next().await {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let handle = AppHandle(shared);
        let documents = {
            let mut state = handle.state();
            let Some(project) = state
                .project
                .as_mut()
                .filter(|project| project.id == project_id)
            else {
                return;
            };
            project.watch_revision += 1;
            let insensitive = project.case_insensitive_root;
            let document_paths = project
                .documents
                .values()
                .map(|document| document.path())
                .collect::<Vec<_>>();
            refresh_document_targets(&change, &document_paths, insensitive)
        };
        for path in documents {
            handle
                .refresh_document_external_change(project_id, &path)
                .await;
        }
        if let Err(error) = handle.semantic_watch_for_project(project_id, &change).await {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_snapshot_watch_refresh_failed"
            );
        }
    }
    if let Some(shared) = shared.upgrade() {
        let handle = AppHandle(shared);
        let mut state = handle.state();
        if state
            .project
            .as_ref()
            .is_some_and(|project| project.id == project_id)
        {
            state.capability_unavailable(watcher_error(None));
        }
    }
}

pub(super) fn watcher_error(cause: Option<ErrorCode>) -> AppError {
    let mut error = AppError::builder(ErrorCode::from_static("app.workspace_watcher_unavailable"));
    if let Some(cause) = cause {
        error = error.cause(cause);
    }
    error.build()
}

fn refresh_document_targets(
    change: &workspace::WorkspaceChange,
    paths: &[WorkspacePath],
    insensitive: bool,
) -> Vec<WorkspacePath> {
    match change {
        workspace::WorkspaceChange::PathChanged(changed) => paths
            .iter()
            .filter(|path| path_matches(path.as_str(), changed.as_str(), insensitive))
            .cloned()
            .collect(),
        workspace::WorkspaceChange::RescanRequired | _ => paths.to_vec(),
    }
}

fn path_matches(path: &str, changed: &str, insensitive: bool) -> bool {
    if insensitive {
        let path = path.to_lowercase();
        let changed = changed.to_lowercase();
        path == changed
            || path
                .strip_prefix(&changed)
                .is_some_and(|rest| rest.starts_with('/'))
    } else {
        path == changed
            || path
                .strip_prefix(changed)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("path")
    }

    #[test]
    fn changed_documents_refresh_only_affected_files() {
        let first = path("docs/one.md");
        let second = path("docs/two.md");
        let paths = [first, second];
        let change = workspace::WorkspaceChange::PathChanged(path("docs/one.md"));
        assert_eq!(
            refresh_document_targets(&change, &paths, false),
            vec![path("docs/one.md")]
        );
    }

    #[test]
    fn rescan_refreshes_every_document() {
        let first = path("docs/one.md");
        let second = path("docs/two.md");
        let paths = [first, second];
        let change = workspace::WorkspaceChange::RescanRequired;
        assert_eq!(refresh_document_targets(&change, &paths, false), paths);
    }

    #[test]
    fn case_insensitive_paths_match() {
        let document = path("Canvas.md");
        let paths = [document.clone()];
        let change = workspace::WorkspaceChange::PathChanged(path("canvas.md"));
        assert_eq!(
            refresh_document_targets(&change, &paths, true),
            vec![document]
        );
        assert!(refresh_document_targets(&change, &paths, false).is_empty());
    }

    #[test]
    fn unmatched_changes_refresh_nothing() {
        let paths = [path("docs/one.md")];
        let change = workspace::WorkspaceChange::PathChanged(path("other/file.txt"));
        assert!(refresh_document_targets(&change, &paths, false).is_empty());
    }
}
