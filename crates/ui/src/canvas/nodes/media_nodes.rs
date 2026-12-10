use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::node_card::{IMAGE_WORLD_WIDTH, image_frame_size_for};
use crate::canvas::projection::NodeViewModel;
use crate::design::media::cache::ThumbnailPresentation;
use crate::design::media::frame::{MediaBadge, MediaFit, MediaFrame};
use crate::design::media::waveform::Waveform;
use crate::design::typography;

pub fn body(
    view: &NodeViewModel,
    zoom: f32,
    poster: Option<Arc<RenderImage>>,
    duration: Option<Duration>,
    peaks: Option<Arc<[f32]>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let Some(media) = view.media.as_ref() else {
        return unavailable(cx);
    };
    let aspect = media.aspect.or(Some(16. / 9.));
    let (width, height) = image_frame_size_for(aspect, zoom, IMAGE_WORLD_WIDTH);
    if !media.has_result {
        return unavailable(cx);
    }
    match media.item.asset_type() {
        app::AssetType::Video => {
            let mut frame = MediaFrame::new(
                ElementId::NamedChild(
                    Arc::new(ElementId::Name(
                        format!("node-media-{}", view.id.as_str()).into(),
                    )),
                    "video".into(),
                ),
                media.item.source().clone(),
            )
            .asset_type(app::AssetType::Video)
            .fit(MediaFit::Contain)
            .backdrop(theme_backdrop(theme.mode))
            .when_some(duration, |frame, duration| {
                frame.badge(MediaBadge::Duration(duration))
            })
            .paint_size(Some(size(px(width), px(height))));
            if let Some(poster) = poster.as_ref() {
                frame = frame.presentation(presentation(poster));
            }
            frame.into_any_element()
        }
        app::AssetType::Audio => {
            let peaks: Arc<[f32]> = peaks.unwrap_or_else(|| Arc::from(Vec::<f32>::new()));
            let mut column = v_flex()
                .w(px(width))
                .h(px(height.min(72. * zoom)))
                .min_w_0()
                .items_center()
                .justify_center()
                .rounded(theme.style.radius.sm)
                .bg(theme.colors.surface.sunken)
                .child(
                    div().w_full().px(theme.style.space.control_gap).child(
                        Waveform::new(
                            ElementId::Name(format!("node-waveform-{}", view.id.as_str()).into()),
                            peaks,
                        )
                        .enabled(false)
                        .height(px(32. * zoom)),
                    ),
                );
            if let Some(duration) = duration {
                column = column.child(
                    typography(
                        div(),
                        TypographyRole::Metadata,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(crate::format::media_duration(duration))),
                );
            }
            column.into_any_element()
        }
        _ => unavailable(cx),
    }
}

fn presentation(image: &Arc<RenderImage>) -> ThumbnailPresentation {
    let size = image.size(0);
    ThumbnailPresentation::extracted(image.clone(), u32::from(size.width), u32::from(size.height))
}

fn unavailable(cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .child(
            typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                .text_color(theme.colors.text.muted)
                .child(Label::new(t!("node.media.unavailable"))),
        )
        .into_any_element()
}

fn theme_backdrop(mode: theme::ResolvedMode) -> theme::MediaBackdrop {
    match mode {
        theme::ResolvedMode::Light => theme::MediaBackdrop::Light,
        theme::ResolvedMode::Dark => theme::MediaBackdrop::Dark,
    }
}
