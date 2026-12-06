use std::path::Path;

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
        let canvases = {
            let mut state = handle.state();
            let Some(project) = state
                .project
                .as_mut()
                .filter(|project| project.id == project_id)
            else {
                return;
            };
            project.watch_revision += 1;
            match change {
                workspace::WorkspaceChange::PathChanged(ref path) => {
                    let matching: Vec<_> = project
                        .canvases
                        .iter()
                        .filter(|(_, canvas)| {
                            Path::new(canvas.path.as_str()).starts_with(path.as_str())
                        })
                        .map(|(id, _)| *id)
                        .collect();
                    if matching.is_empty() {
                        project.canvases.keys().copied().collect()
                    } else {
                        matching
                    }
                }
                _ => project.canvases.keys().copied().collect(),
            }
        };
        for id in canvases {
            handle.refresh_external_change(id).await;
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
