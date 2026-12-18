extern crate gpui_kit as gpui;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Pixels,
    Render, SharedString, Size, Styled as _, Subscription, Window, div, px,
};
use rust_i18n::t;
use theme::AppTheme;

use super::audio::AudioPlayer;
use super::cache::{ImageMetadata, ThumbnailCache, ThumbnailRequest};
use super::frame::{MediaFit, MediaFrame};
use super::playback::{PlaybackKind, PlaybackSource, stop_current};
use super::video::VideoPlayer;
use crate::design::dialog::{
    AppDialog, AppDialogWindowExt as _, DialogActions, DialogSize, DialogVariant,
    dialog_body_max_height_within, dialog_chrome_size,
};

const PREVIEW_VIEWPORT_FRACTION: f32 = 0.85;
const PREVIEW_CONTENT_HEIGHT_RATIO: f32 = 0.55;

pub(crate) fn preview_display_size(
    natural: Size<Pixels>,
    viewport: Size<Pixels>,
    theme: &AppTheme,
) -> Size<Pixels> {
    if natural.width <= px(0.) || natural.height <= px(0.) {
        return natural;
    }
    let limit = preview_content_limit(theme, viewport);
    let scale = (limit.width / natural.width)
        .min(limit.height / natural.height)
        .min(1.);
    Size {
        width: natural.width * scale,
        height: natural.height * scale,
    }
}

fn preview_content_limit(theme: &AppTheme, viewport: Size<Pixels>) -> Size<Pixels> {
    let chrome = dialog_chrome_size(theme);
    let padding = theme.style.space.panel_padding;
    let border = theme.style.border.width;
    Size {
        width: (viewport.width * PREVIEW_VIEWPORT_FRACTION - chrome.width)
            .min(viewport.width - theme.style.layout.overlay_edge_margin * 2. - padding * 2.)
            .max(px(1.)),
        height: (viewport.height * PREVIEW_VIEWPORT_FRACTION - chrome.height - border)
            .min(
                dialog_body_max_height_within(theme, viewport.height, None) - padding * 2. - border,
            )
            .max(px(1.)),
    }
}

pub(crate) fn preview_dialog_size(
    display: Size<Pixels>,
    viewport: Size<Pixels>,
    theme: &AppTheme,
) -> Size<Pixels> {
    let chrome = dialog_chrome_size(theme);
    let body_chrome = theme.style.space.panel_padding * 2. + theme.style.border.width;
    Size {
        width: (display.width + chrome.width)
            .max(theme.style.layout.dialog_sm)
            .min(viewport.width * PREVIEW_VIEWPORT_FRACTION),
        height: display.height + chrome.height + body_chrome,
    }
}

pub(crate) struct MediaPreview {
    thumbnails: Entity<ThumbnailCache>,
    request: ThumbnailRequest,
    display: Size<Pixels>,
    _thumbnails_subscription: Subscription,
}

impl MediaPreview {
    pub(crate) fn new(
        thumbnails: Entity<ThumbnailCache>,
        request: ThumbnailRequest,
        display: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        Self {
            thumbnails,
            request,
            display,
            _thumbnails_subscription,
        }
    }
}

impl Render for MediaPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let presentation = self.thumbnails.read(cx).presentation(&self.request);
        let display = presentation
            .image_metadata()
            .and_then(ImageMetadata::oriented_size)
            .map(|natural| {
                preview_display_size(natural, window.viewport_size(), cx.global::<AppTheme>())
            })
            .unwrap_or(self.display);
        let aspect = display.width / display.height;
        div().w_full().flex().justify_center().child(
            MediaFrame::new(
                self.request.item.id().clone(),
                self.request.item.source().clone(),
            )
            .asset_type(self.request.item.asset_type())
            .fit(MediaFit::Contain)
            .aspect(Some(aspect))
            .paint_size(Some(display))
            .presentation(presentation),
        )
    }
}

enum PreviewPlayer {
    Video(Entity<VideoPlayer>),
    Audio(Entity<AudioPlayer>),
}

pub(crate) struct PlaybackPreview {
    player: PreviewPlayer,
    closed: bool,
    _release: Subscription,
}

impl PlaybackPreview {
    fn new(
        kind: PlaybackKind,
        id: ElementId,
        source: PlaybackSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let player = match kind {
            PlaybackKind::Video => PreviewPlayer::Video(
                cx.new(|cx| VideoPlayer::new(id, source, window, cx).play_on_ready()),
            ),
            PlaybackKind::Audio => PreviewPlayer::Audio(
                cx.new(|cx| AudioPlayer::new(id, source, window, cx).play_on_ready()),
            ),
        };
        let release = cx.on_release(|preview, cx| {
            if preview.closed {
                return;
            }
            preview.closed = true;
            Self::close_player(&preview.player, cx);
        });
        Self {
            player,
            closed: false,
            _release: release,
        }
    }

    fn close_player(player: &PreviewPlayer, cx: &mut App) {
        match player {
            PreviewPlayer::Video(player) => player.update(cx, |player, cx| player.close(cx)),
            PreviewPlayer::Audio(player) => player.update(cx, |player, cx| player.close(cx)),
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        Self::close_player(&self.player, cx);
        cx.notify();
    }
}

impl Render for PlaybackPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        match &self.player {
            PreviewPlayer::Video(player) => div()
                .w_full()
                .h_full()
                .min_w_0()
                .child(player.clone())
                .into_any_element(),
            PreviewPlayer::Audio(player) => div()
                .w_full()
                .min_w_0()
                .child(player.clone())
                .into_any_element(),
        }
    }
}

pub(crate) fn open_playback_preview_dialog(
    dialog_id: String,
    title: SharedString,
    kind: PlaybackKind,
    source: PlaybackSource,
    window: &mut Window,
    cx: &mut App,
) {
    stop_current(cx);
    let player_id = ElementId::Name(format!("{dialog_id}-player").into());
    let preview = cx.new(|cx| PlaybackPreview::new(kind, player_id, source, window, cx));
    let theme = cx.global::<AppTheme>().clone();
    let height = window.viewport_size().height * PREVIEW_CONTENT_HEIGHT_RATIO;
    window.open_app_dialog(cx, move |window, _cx| {
        let preview = preview.clone();
        let close_preview = preview.clone();
        AppDialog::new(dialog_id.clone())
            .variant(DialogVariant::Form)
            .size(DialogSize::Preview)
            .title(title.clone())
            .actions(DialogActions::new().cancel(t!("shell.action.close")))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(kind == PlaybackKind::Video, |body| body.h(height))
                    .child(preview),
            )
            .max_h(
                window.viewport_size().height - theme.style.layout.overlay_edge_margin * 2.0,
            )
            .on_close(move |_, cx| {
                close_preview.update(cx, |preview, cx| preview.close(cx));
            })
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Pixels, Render, SharedString,
        Size, Styled as _, TestAppContext, Window, div, px,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{
        PREVIEW_VIEWPORT_FRACTION, PlaybackKind, PlaybackSource, open_playback_preview_dialog,
        preview_content_limit, preview_display_size,
    };
    use crate::design::dialog::dialog_chrome_size;
    use crate::design::media::playback::test_support;

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    struct PreviewHost;

    impl Render for PreviewHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[gpui_kit::test]
    fn closing_playback_preview_dialog_closes_player_session(cx: &mut TestAppContext) {
        cx.update(test_support::install_theme);
        let (runtime, _fake) = cx.update(test_support::install);
        let (_, window) = cx.add_window_view(|window, cx| {
            Root::new(cx.new(|_| PreviewHost), window, cx)
        });
        window.update(|window, cx| {
            open_playback_preview_dialog(
                "preview-close-test".to_owned(),
                SharedString::from("clip.mp4"),
                PlaybackKind::Video,
                PlaybackSource::new("/media/clip.mp4"),
                window,
                cx,
            );
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        let session = window
            .update(|_, cx| runtime.read(cx).current().map(|session| session.id()))
            .expect("preview player session");
        window.update(|window, cx| {
            window.click("preview-close-test-cancel", cx);
        });
        window.run_until_parked();
        window.cx.background_executor.advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(runtime.read(cx).session(session).is_none());
            assert!(!window.has_active_dialog(cx));
        });
    }

    fn viewport() -> Size<Pixels> {
        Size {
            width: px(1280.),
            height: px(800.),
        }
    }

    fn display(width: f32, height: f32) -> Size<Pixels> {
        preview_display_size(
            Size {
                width: px(width),
                height: px(height),
            },
            viewport(),
            &theme(),
        )
    }

    #[test]
    fn preview_keeps_small_images_at_their_natural_size() {
        assert_eq!(
            display(320., 200.),
            Size {
                width: px(320.),
                height: px(200.),
            }
        );
    }

    #[test]
    fn preview_caps_landscape_images_to_the_viewport_fraction() {
        let theme = theme();
        let viewport = viewport();
        let chrome = dialog_chrome_size(&theme);
        let display = display(4000., 1000.);
        assert!(
            ((display.width + chrome.width - viewport.width * PREVIEW_VIEWPORT_FRACTION) / px(1.))
                .abs()
                < 0.5
        );
        assert!((display.width / display.height - 4.).abs() < 0.001);
    }

    #[test]
    fn preview_caps_portrait_images_by_the_viewport_height() {
        let theme = theme();
        let viewport = viewport();
        let limit = preview_content_limit(&theme, viewport);
        let display = display(2000., 4000.);
        assert!(((display.height - limit.height) / px(1.)).abs() < 0.5);
        assert!((display.width / display.height - 0.5).abs() < 0.001);
    }

    #[test]
    fn preview_keeps_extreme_aspect_ratios_inside_the_cap() {
        let theme = theme();
        let viewport = viewport();
        let limit = preview_content_limit(&theme, viewport);
        for (width, height) in [(10000., 100.), (100., 10000.)] {
            let display = display(width, height);
            assert!(display.width > px(0.) && display.height > px(0.));
            assert!(display.width <= limit.width + px(0.5));
            assert!(display.height <= limit.height + px(0.5));
            assert!((display.width / display.height - width / height).abs() < 0.001);
        }
    }
}
