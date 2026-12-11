use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::node_card::{IMAGE_WORLD_WIDTH, image_frame_size_for, media_radius};
use crate::canvas::projection::{NodeMedia, NodeViewModel};
use crate::design::icons::{Concept, concept};
use crate::design::media::card::{frame_presentation, nearest_frame};
use crate::design::media::extract::ScrubFrames;
use crate::design::media::frame::{MediaBadge, MediaFit, MediaFrame};
use crate::design::media::waveform::Waveform;
use crate::design::{icon_button, typography};

pub type ScrubHandler = Rc<dyn Fn(Option<f32>, &mut Window, &mut App)>;
pub type PlayHandler = Rc<dyn Fn(&app::NodeId, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub struct MediaNodeInteraction {
    pub frames: Option<ScrubFrames>,
    pub hover_fraction: Option<f32>,
    pub on_scrub: Option<ScrubHandler>,
    pub on_play: Option<PlayHandler>,
}

pub fn body(
    view: &NodeViewModel,
    zoom: f32,
    poster: Option<Arc<RenderImage>>,
    duration: Option<Duration>,
    peaks: Option<Arc<[f32]>>,
    interaction: MediaNodeInteraction,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let Some(media) = view.media.as_ref() else {
        return unavailable(cx);
    };
    let aspect = media.aspect.or(Some(16. / 9.));
    let (_, height) = image_frame_size_for(aspect, zoom, IMAGE_WORLD_WIDTH);
    if !media.has_result {
        return unavailable(cx);
    }
    match media.item.asset_type() {
        app::AssetType::Video => video_body(view, media, zoom, poster, duration, interaction, cx),
        app::AssetType::Audio => {
            let peaks: Arc<[f32]> = peaks.unwrap_or_else(|| Arc::from(Vec::<f32>::new()));
            let waveform_row = h_flex()
                .w_full()
                .items_center()
                .gap(theme.style.space.control_gap)
                .when_some(interaction.on_play, |row, on_play| {
                    let node = view.id.clone();
                    row.child(
                        icon_button(
                            ElementId::Name(format!("node-audio-play-{}", view.id.as_str()).into()),
                            concept(Concept::Run),
                            t!("media.player.play").into_owned(),
                            true,
                            cx,
                        )
                        .with_size(Size::XSmall)
                        .on_click(move |_, window, cx| on_play(&node, window, cx)),
                    )
                })
                .child(
                    div().flex_1().min_w_0().child(
                        Waveform::new(
                            ElementId::Name(format!("node-waveform-{}", view.id.as_str()).into()),
                            peaks,
                        )
                        .enabled(false)
                        .height(px(32. * zoom)),
                    ),
                );
            let mut column = v_flex()
                .id(ElementId::Name(
                    format!("node-audio-{}", view.id.as_str()).into(),
                ))
                .test_support()
                .w_full()
                .h(px(height.min(72. * zoom)))
                .min_w_0()
                .items_center()
                .justify_center()
                .rounded(media_radius(theme, zoom))
                .bg(theme.colors.surface.sunken)
                .child(
                    div()
                        .w_full()
                        .px(theme.style.space.control_gap)
                        .child(waveform_row),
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

fn video_body(
    view: &NodeViewModel,
    media: &NodeMedia,
    zoom: f32,
    poster: Option<Arc<RenderImage>>,
    duration: Option<Duration>,
    interaction: MediaNodeInteraction,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let aspect = media.aspect.or(Some(16. / 9.));
    let (_, height) = image_frame_size_for(aspect, zoom, IMAGE_WORLD_WIDTH);
    let hovered_frame = interaction
        .hover_fraction
        .and_then(|fraction| nearest_frame(interaction.frames.as_deref()?, duration, fraction));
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
    .fill_container()
    .corner_radius(media_radius(theme, zoom))
    .backdrop(theme_backdrop(theme.mode))
    .when_some(duration, |frame, duration| {
        frame.badge(MediaBadge::Duration(duration))
    });
    if let Some(image) = hovered_frame.as_ref().or(poster.as_ref()) {
        frame = frame.presentation(frame_presentation(image));
    }
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let prepaint_bounds = bounds.clone();
    let move_bounds = bounds.clone();
    let hover_handler = interaction.on_scrub.clone();
    let exit_handler = interaction.on_scrub;
    let scrub_indicator = interaction.hover_fraction.map(|fraction| {
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .h(px(2.))
            .w(relative(fraction.clamp(0., 1.)))
            .bg(theme.colors.accent.default)
            .into_any_element()
    });
    div()
        .id(ElementId::Name(
            format!("node-media-hover-{}", view.id.as_str()).into(),
        ))
        .test_support()
        .relative()
        .w_full()
        .h(px(height))
        .child(frame)
        .on_prepaint(move |bounds, _, _| prepaint_bounds.set(Some(bounds)))
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let Some(bounds) = move_bounds.get() else {
                return;
            };
            let width = bounds.size.width.as_f32();
            if width <= 0. {
                return;
            }
            let offset = event.position.x.as_f32() - bounds.origin.x.as_f32();
            let fraction = ((offset / width).clamp(0., 1.) * 200.).round() / 200.;
            if let Some(handler) = &hover_handler {
                handler(Some(fraction), window, cx);
            }
        })
        .on_hover(move |hovered, window, cx| {
            if !*hovered && let Some(handler) = &exit_handler {
                handler(None, window, cx);
            }
        })
        .when_some(scrub_indicator, |wrapper, indicator| {
            wrapper.child(indicator)
        })
        .into_any_element()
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
