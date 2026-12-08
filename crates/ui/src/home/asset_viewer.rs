use gpui_kit::*;

pub fn open_image_viewer(
    items: Vec<app::AssetFileSource>,
    initial_ix: usize,
    _window: &mut Window,
    _cx: &mut App,
) {
    logging::debug!(count = items.len(), initial_ix, "image viewer requested");
}

pub fn open_video_viewer(path: app::AssetFileSource, _window: &mut Window, _cx: &mut App) {
    logging::debug!(size = path.size(), "video viewer unavailable");
}
