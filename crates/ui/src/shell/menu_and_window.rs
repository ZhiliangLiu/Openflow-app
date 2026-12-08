use std::sync::{Mutex, OnceLock};

use gpui_kit::*;

use crate::state::{AppState, WindowGeometryState};

actions!(
    openflow_shell,
    [
        NewProject,
        OpenSettings,
        OpenCommandPalette,
        OpenGithub,
        QuitApplication
    ]
);

static PROTOCOL_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn protocol_queue() -> &'static Mutex<Vec<String>> {
    PROTOCOL_URLS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn sync_keymap_and_menus(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-k", OpenCommandPalette, None),
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-n", NewProject, None),
    ]);
    cx.set_menus([
        Menu::new(rust_i18n::t!("menu.file").into_owned()).items([
            MenuItem::action(rust_i18n::t!("menu.new_project").into_owned(), NewProject),
            MenuItem::action(rust_i18n::t!("menu.settings").into_owned(), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(rust_i18n::t!("menu.quit").into_owned(), QuitApplication),
        ]),
        Menu::new(rust_i18n::t!("menu.view").into_owned()).items([MenuItem::action(
            rust_i18n::t!("command.placeholder").into_owned(),
            OpenCommandPalette,
        )]),
        Menu::new(rust_i18n::t!("menu.help").into_owned()).items([MenuItem::action(
            rust_i18n::t!("menu.github").into_owned(),
            OpenGithub,
        )]),
    ]);
    logging::debug!("keymap and menus synchronized");
}

pub fn clamp_window_bounds(
    saved: WindowGeometryState,
    displays: &[Bounds<Pixels>],
) -> Bounds<Pixels> {
    let width = px(saved.width.max(960.0));
    let height = px(saved.height.max(600.0));
    let origin = point(px(saved.x.unwrap_or(0.0)), px(saved.y.unwrap_or(0.0)));
    let candidate = Bounds::new(origin, size(width, height));
    if displays.is_empty() {
        return candidate;
    }
    if displays
        .iter()
        .any(|display| display.intersects(&candidate))
    {
        return candidate;
    }
    let display = displays
        .first()
        .copied()
        .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(800.0))));
    let x = display.origin.x + (display.size.width - width) / 2.0;
    let y = display.origin.y + (display.size.height - height) / 2.0;
    Bounds::new(point(x, y), size(width, height))
}

pub fn install_close_guard(window: &mut Window, app_state: WeakEntity<AppState>, cx: &mut App) {
    window.on_window_should_close(cx, move |_, cx| {
        let Some(state) = app_state.upgrade() else {
            return true;
        };
        let modified = state
            .read(cx)
            .snapshot()
            .canvases()
            .iter()
            .any(|canvas| canvas.is_modified());
        if modified {
            logging::warn!(reason = "unsaved_canvas", "window close blocked");
        }
        !modified
    });
}

pub fn enqueue_protocol_urls(urls: Vec<String>) {
    if urls.is_empty() {
        return;
    }
    if let Ok(mut queue) = protocol_queue().lock() {
        let count = urls.len();
        queue.extend(urls);
        if queue.len() > 20 {
            let excess = queue.len() - 20;
            queue.drain(0..excess);
        }
        logging::debug!(count, "protocol urls queued");
    }
}

pub fn drain_protocol_urls() -> Vec<String> {
    protocol_queue()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::clamp_window_bounds;
    use crate::state::WindowGeometryState;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn offscreen_bounds_are_centered() {
        let saved = WindowGeometryState {
            x: Some(9000.0),
            y: Some(9000.0),
            width: 1000.0,
            height: 700.0,
            fullscreen: false,
        };
        let display = Bounds::new(point(px(0.0), px(0.0)), size(px(1440.0), px(900.0)));
        let bounds = clamp_window_bounds(saved, &[display]);
        assert_eq!(bounds.size.width, px(1000.0));
        assert!(bounds.origin.x < px(1440.0));
    }
}
