use gpui_kit::base::h_flex;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::*;
use rust_i18n::t;

use crate::design::media::frame::MediaItem;
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult, ViewerOrigin};
use crate::design::{action_button, alert_dialog_style, dialog_width};
use crate::state::ErrorCenter;

fn asset_name(path: &app::AssetPath) -> SharedString {
    path.as_str()
        .rsplit('/')
        .next()
        .unwrap_or(path.as_str())
        .to_owned()
        .into()
}

fn reveal_asset(handle: app::AppHandle, path: std::path::PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        if let Err(error) = handle.reveal_storage_path(path).await {
            logging::warn!(error.code = %error.code(), "asset reveal failed");
            cx.update(|cx| {
                ErrorCenter::report("assets.reveal", error, cx);
            });
        }
    })
    .detach();
}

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

pub fn open_video_viewer(
    source: app::AssetFileSource,
    handle: app::AppHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let path = source.absolute_path().to_path_buf();
    let title = asset_name(source.path());
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let reveal_handle = handle.clone();
        let reveal_path = path.clone();
        let ok_handle = handle.clone();
        let ok_path = path.clone();
        alert_dialog_style(alert, dialog_width(px(440.0), window), cx)
            .title(title.clone())
            .description(t!("assets.viewer.video_unavailable"))
            .on_ok(move |_, _, cx| {
                reveal_asset(ok_handle.clone(), ok_path.clone(), cx);
                true
            })
            .footer(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("asset-video-cancel", true, cx)
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        action_button("asset-video-reveal", true, cx)
                            .primary()
                            .label(t!("assets.viewer.reveal"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                reveal_asset(reveal_handle.clone(), reveal_path.clone(), cx);
                            }),
                    ),
            )
    });
}
