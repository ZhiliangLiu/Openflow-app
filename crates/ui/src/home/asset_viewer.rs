use crate::design::media::frame::MediaItem;
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult, ViewerOrigin};
use gpui_kit::*;

pub(crate) fn open_image_viewer(
    handle: app::AppHandle,
    items: Vec<MediaItem>,
    initial_index: usize,
    origin: Option<ViewerOrigin>,
    window: &mut Window,
    cx: &mut App,
) -> ViewerOpenResult {
    MediaViewer::open(handle, items, initial_index, origin, window, cx)
}
