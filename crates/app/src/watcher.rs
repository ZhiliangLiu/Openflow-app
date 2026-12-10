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
        let (canvases, documents) = {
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
            let paths = project
                .canvases
                .iter()
                .map(|(id, canvas)| (*id, &canvas.path))
                .collect::<Vec<_>>();
            let document_paths = project
                .documents
                .values()
                .map(|document| document.path())
                .collect::<Vec<_>>();
            (
                refresh_targets(&change, &paths, insensitive),
                refresh_document_targets(&change, &document_paths, insensitive),
            )
        };
        for id in canvases {
            handle.refresh_external_change(id).await;
        }
        for path in documents {
            handle.refresh_document_external_change(&path).await;
        }
        if let Err(error) = handle.semantic_watch(&change).await {
            logging::warn!(
                error.code = %error.code(),
                "semantic snapshot watch refresh failed"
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

pub(super) fn watcher_error(cause: Option<WorkspaceError>) -> AppError {
    let mut error = AppError::builder(ErrorCode::from_static("app.workspace_watcher_unavailable"));
    if let Some(cause) = cause {
        error = error.cause(cause.code());
    }
    error.build()
}

fn refresh_targets(
    change: &workspace::WorkspaceChange,
    paths: &[(CanvasId, &WorkspacePath)],
    insensitive: bool,
) -> Vec<CanvasId> {
    match change {
        workspace::WorkspaceChange::PathChanged(changed) => paths
            .iter()
            .filter(|(_, path)| path_matches(path.as_str(), changed.as_str(), insensitive))
            .map(|(id, _)| *id)
            .collect(),
        workspace::WorkspaceChange::RescanRequired | _ => paths.iter().map(|(id, _)| *id).collect(),
    }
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

    fn id(value: u64) -> CanvasId {
        CanvasId(value)
    }

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("path")
    }

    #[test]
    fn agent_directory_changes_do_not_refresh_canvases() {
        let canvas_path = path("Canvas.json");
        let paths = [(id(1), &canvas_path)];
        let change = workspace::WorkspaceChange::PathChanged(path(".agent/session.jsonl"));
        assert!(refresh_targets(&change, &paths, false).is_empty());
    }

    #[test]
    fn canvas_under_ignored_directory_is_refreshed() {
        let canvas_path = path("assets/Canvas.json");
        let paths = [(id(1), &canvas_path)];
        let change = workspace::WorkspaceChange::PathChanged(path("assets/Canvas.json"));
        assert_eq!(refresh_targets(&change, &paths, false), vec![id(1)]);
    }

    #[test]
    fn case_insensitive_paths_match() {
        let canvas_path = path("Canvas.json");
        let paths = [(id(1), &canvas_path)];
        let change = workspace::WorkspaceChange::PathChanged(path("canvas.json"));
        assert_eq!(refresh_targets(&change, &paths, true), vec![id(1)]);
        assert!(refresh_targets(&change, &paths, false).is_empty());
    }

    #[test]
    fn rescan_refreshes_all() {
        let first = path("one.json");
        let second = path("two.json");
        let paths = [(id(1), &first), (id(2), &second)];
        let change = workspace::WorkspaceChange::RescanRequired;
        assert_eq!(refresh_targets(&change, &paths, false), vec![id(1), id(2)]);
    }

    #[test]
    fn no_matching_canvas_means_no_refresh() {
        let canvas_path = path("Canvas.json");
        let paths = [(id(1), &canvas_path)];
        let change = workspace::WorkspaceChange::PathChanged(path("other/file.txt"));
        assert!(refresh_targets(&change, &paths, false).is_empty());
    }
}
