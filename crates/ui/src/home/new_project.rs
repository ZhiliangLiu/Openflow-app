use gpui_kit::*;

use crate::state::AppState;

pub fn open_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: Entity<AppState>,
    _window: &mut Window,
    cx: &mut App,
) {
    let handle = app_state.read(cx).handle().clone();
    cx.spawn(async move |cx| {
        let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
            return;
        };
        let directory = folder.path().to_path_buf();
        let status = match handle.check_project_directory(&directory).await {
            Ok(status) => status,
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    error.id = %error.id(),
                    "new project directory check failed"
                );
                return;
            }
        };
        if !status.exists() || !status.is_writable() {
            logging::warn!(state = "unusable", "new project directory unavailable");
            return;
        }
        let result = if status.is_empty() {
            let mut request = app::NewProject::new(directory);
            if let Some(prompt) = initial_prompt.filter(|prompt| !prompt.trim().is_empty()) {
                request = request.with_message(app::PendingAgentMessage::new(prompt));
            }
            handle.create_project(request).await
        } else {
            handle
                .open_project(app::ProjectLocation::new(directory))
                .await
        };
        match result {
            Ok(project) => {
                logging::info!("project opened from new project dialog");
                cx.update(|cx| {
                    cx.refresh_windows();
                });
                let _ = project;
            }
            Err(error) => logging::warn!(
                error.code = %error.code(),
                error.id = %error.id(),
                "new project failed"
            ),
        }
    })
    .detach();
}
