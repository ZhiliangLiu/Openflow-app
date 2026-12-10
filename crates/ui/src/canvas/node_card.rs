use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use app::AppHandle;
use app::playback::PixelSize;
use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::nodes::media_nodes::{MediaNodeInteraction, PlayHandler, ScrubHandler};
use crate::canvas::nodes::{
    self, NodeKind, basic, generation, media_nodes, scene_nodes, truman_map,
};
use crate::canvas::projection::{COLOR_BLOCK_SIZE, NodeMedia, NodeViewModel, ZoomTier};
use crate::design::HoldToConfirmButton;
use crate::design::icons::{Concept, concept};
use crate::design::media::audio::AudioPlayer;
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache as MediaCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource};
use crate::design::media::generation::GenerationStatus;
use crate::design::media::video::VideoPlayer;
use crate::design::status::StatusDot;
use crate::design::typography;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeCardAction {
    Refresh,
    Remove,
    More,
}

pub type NodeCardActionHandler = Rc<dyn Fn(NodeCardAction, &app::NodeId, &mut Window, &mut App)>;
pub type ScrubNotify = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeCardState {
    pub hovered: bool,
    pub selected: bool,
}

impl NodeCardState {
    pub fn new(hovered: bool, selected: bool) -> Self {
        Self { hovered, selected }
    }
}

#[derive(Clone)]
pub enum NodePlaybackPlayer {
    Video(Entity<VideoPlayer>),
    Audio(Entity<AudioPlayer>),
}

#[derive(Clone)]
pub struct NodePlayback {
    node: app::NodeId,
    player: NodePlaybackPlayer,
}

impl NodePlayback {
    pub fn new(node: app::NodeId, player: NodePlaybackPlayer) -> Self {
        Self { node, player }
    }

    pub fn node(&self) -> &app::NodeId {
        &self.node
    }

    pub fn player(&self) -> &NodePlaybackPlayer {
        &self.player
    }

    pub fn close(&self, cx: &mut App) {
        match &self.player {
            NodePlaybackPlayer::Video(player) => {
                player.update(cx, |player, cx| player.close(cx));
            }
            NodePlaybackPlayer::Audio(player) => {
                player.update(cx, |player, cx| player.close(cx));
            }
        }
    }

    pub fn toggle_transport(&self, cx: &mut App) {
        match &self.player {
            NodePlaybackPlayer::Video(player) => {
                player.update(cx, |player, cx| player.toggle_transport(cx));
            }
            NodePlaybackPlayer::Audio(player) => {
                player.update(cx, |player, cx| player.toggle_transport(cx));
            }
        }
    }
}

#[derive(Clone)]
pub struct NodeCardRenderer {
    thumbnails: Entity<MediaCache>,
    app: AppHandle,
    focus: FocusHandle,
    actions: Option<NodeCardActionHandler>,
    playback: Rc<RefCell<Option<NodePlayback>>>,
    scrub: Rc<RefCell<Option<(app::NodeId, f32)>>>,
    scrub_notify: Option<ScrubNotify>,
    playback_action: Option<PlayHandler>,
    extractor: Entity<ExtractionService>,
}

impl NodeCardRenderer {
    pub fn new(
        thumbnails: Entity<MediaCache>,
        app: AppHandle,
        focus: FocusHandle,
        cx: &mut App,
    ) -> Self {
        let extractor = ExtractionService::ensure(cx, Some(app.clone()));
        Self {
            thumbnails,
            app,
            focus,
            actions: None,
            playback: Rc::new(RefCell::new(None)),
            scrub: Rc::new(RefCell::new(None)),
            scrub_notify: None,
            playback_action: None,
            extractor,
        }
    }

    pub fn extractor(&self) -> &Entity<ExtractionService> {
        &self.extractor
    }

    pub fn playback(&self) -> Option<NodePlayback> {
        self.playback.borrow().clone()
    }

    pub fn set_playback(&self, playback: Option<NodePlayback>) {
        *self.playback.borrow_mut() = playback;
    }

    pub fn with_actions(mut self, actions: NodeCardActionHandler) -> Self {
        self.actions = Some(actions);
        self
    }

    pub fn with_scrub_notify(mut self, notify: ScrubNotify) -> Self {
        self.scrub_notify = Some(notify);
        self
    }

    pub fn with_playback_action(mut self, action: PlayHandler) -> Self {
        self.playback_action = Some(action);
        self
    }

    fn hover_fraction(&self, node: &app::NodeId) -> Option<f32> {
        self.scrub
            .borrow()
            .as_ref()
            .filter(|(scrubbed, _)| scrubbed == node)
            .map(|(_, fraction)| *fraction)
    }

    fn scrub_handler(&self, node: app::NodeId, item: MediaItem) -> ScrubHandler {
        let scrub = self.scrub.clone();
        let extractor = self.extractor.clone();
        let notify = self.scrub_notify.clone();
        Rc::new(move |fraction, window, cx| {
            *scrub.borrow_mut() = fraction.map(|fraction| (node.clone(), fraction));
            if fraction.is_some() {
                extractor.update(cx, |service, cx| service.request_frames(item.clone(), cx));
            }
            if let Some(notify) = &notify {
                notify(window, cx);
            }
        })
    }

    pub fn thumbnails(&self) -> &Entity<MediaCache> {
        &self.thumbnails
    }

    pub fn app(&self) -> &AppHandle {
        &self.app
    }

    pub fn set_cache(&mut self, cache: Entity<MediaCache>) {
        self.thumbnails = cache;
    }

    pub fn render_card(
        &self,
        view: &NodeViewModel,
        tier: ZoomTier,
        zoom: f32,
        state: NodeCardState,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let kind = nodes::classify_node(&view.node_type);
        let (icon, category) = crate::design::icons::node_kind(kind);
        let color = theme.category(category);
        let namespace = ElementId::Name(view.id.as_str().to_owned().into());
        window.with_element_namespace(namespace, |window| match tier {
            ZoomTier::ColorBlock => {
                let (width, height) = (
                    COLOR_BLOCK_SIZE.width * zoom,
                    COLOR_BLOCK_SIZE.height * zoom,
                );
                let radius = px(f32::from(theme.style.radius.sm) * zoom);
                div()
                    .w(px(width))
                    .h(px(height))
                    .rounded(radius)
                    .bg(color)
                    .into_any_element()
            }
            ZoomTier::SimplifiedCard => h_flex()
                .id(ElementId::Name(
                    format!("node-simplified-{}", view.id.as_str()).into(),
                ))
                .w(rems(SIMPLIFIED_CARD_WIDTH_REMS))
                .min_w_0()
                .overflow_hidden()
                .gap(theme.style.space.control_gap)
                .items_center()
                .p(theme.style.space.node_padding)
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .child(Icon::new(icon).xsmall().text_color(color))
                        .when(!matches!(kind, NodeKind::Group), |stack| {
                            stack.child(
                                div()
                                    .absolute()
                                    .right(px(-2.0))
                                    .bottom(px(-2.0))
                                    .p(px(1.0))
                                    .rounded(theme.style.radius.full)
                                    .bg(theme.colors.surface.node)
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded(theme.style.radius.full)
                                            .bg(view.status.color(&theme)),
                                    ),
                            )
                        }),
                )
                .child(
                    local_text(TypographyRole::Body, cx)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(display_title(view)),
                )
                .into_any_element(),
            ZoomTier::Full => self.full_card(view, kind, zoom, state, window, cx),
        })
    }

    fn full_card(
        &self,
        view: &NodeViewModel,
        kind: NodeKind,
        zoom: f32,
        state: NodeCardState,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let (icon, category) = crate::design::icons::node_kind(kind);
        let is_group = matches!(kind, NodeKind::Group);
        let keyboard_active = state.selected
            && self.focus.contains_focused(window, cx)
            && window.last_input_was_keyboard();
        let reveal = state.hovered || keyboard_active;
        let id = view.id.as_str().to_owned();
        let label = display_title(view);
        let title_tooltip = label.clone();
        let theme_color = theme.category(category);
        let controls = reveal.then(|| self.controls(view, is_group, cx));
        let radius = px(f32::from(theme.style.radius.md) * zoom);
        v_flex()
            .id(ElementId::Name(format!("node-card-{id}").into()))
            .relative()
            .w(rems(CARD_WIDTH_REMS))
            .min_w_0()
            .pb(theme.style.space.node_padding)
            .rounded(radius)
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .child(Icon::new(icon).xsmall().text_color(theme_color))
                            .when(!is_group, |stack| {
                                stack.child(
                                    div()
                                        .absolute()
                                        .right(px(-2.0))
                                        .bottom(px(-2.0))
                                        .p(px(1.0))
                                        .rounded(theme.style.radius.full)
                                        .bg(theme.colors.surface.node)
                                        .child(StatusDot::new(view.status)),
                                )
                            }),
                    )
                    .child(
                        local_text(TypographyRole::Body, cx)
                            .id(ElementId::Name(format!("node-title-{id}").into()))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(label.clone())
                            .tooltip(move |window, cx| {
                                Tooltip::new(title_tooltip.clone()).build(window, cx)
                            }),
                    ),
            )
            .when(!is_group, |card| {
                card.child(self.body(view, kind, zoom, window, cx))
                    .when_some(controls, |card, controls| {
                        card.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .w_full()
                                .min_w_0()
                                .rounded(radius)
                                .bg(theme.colors.surface.node)
                                .border_t(theme.style.border.width)
                                .border_color(theme.colors.border.subtle)
                                .px(theme.style.space.node_padding)
                                .pt(theme.style.space.control_gap)
                                .pb(theme.style.space.node_padding)
                                .child(controls),
                        )
                    })
            })
            .into_any_element()
    }

    fn body(
        &self,
        view: &NodeViewModel,
        kind: NodeKind,
        zoom: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if nodes::is_generation_node(&view.node_type) {
            let media = view.media.as_ref();
            let succeeded = matches!(view.generation, Some(GenerationStatus::Succeeded));
            let aspect = media.map(|media| self.locked_aspect(media, zoom, window, cx));
            let result = match (kind, media) {
                (NodeKind::Image, Some(media)) if succeeded => {
                    let padding = f32::from(cx.global::<AppTheme>().style.space.node_padding);
                    let (width, height) = image_frame_size_for(
                        aspect.flatten(),
                        zoom,
                        media_world_width(media, padding),
                    );
                    Some(self.media_frame(&view.id, media, (width, height), zoom, window, cx))
                }
                _ => None,
            };
            let open = match (kind, media) {
                (NodeKind::Image, Some(media))
                    if succeeded && matches!(media.item.source(), MediaSource::ProjectFile(_)) =>
                {
                    Some(media.item.clone())
                }
                _ => None,
            };
            let context = generation::GenerationCanvasContext {
                app: self.app.clone(),
                actions: self.actions.clone(),
                result,
                open,
                aspect: aspect.flatten(),
            };
            return generation::body(view, zoom, window, cx, context);
        }
        match kind {
            NodeKind::Image => self.image_body(view, zoom, window, cx),
            NodeKind::Video => {
                let player = self
                    .playback
                    .borrow()
                    .as_ref()
                    .filter(|playback| playback.node.as_str() == view.id.as_str())
                    .map(|playback| playback.player.clone());
                match player {
                    Some(NodePlaybackPlayer::Video(player)) => {
                        self.playback_body(player, view, zoom)
                    }
                    Some(NodePlaybackPlayer::Audio(_)) | None => {
                        let (poster, duration, frames) =
                            view.media.as_ref().map_or((None, None, None), |media| {
                                let extractor = self.extractor.read(cx);
                                (
                                    extractor.poster(&media.item),
                                    extractor.duration(&media.item),
                                    extractor.frames(&media.item),
                                )
                            });
                        let on_scrub = view
                            .media
                            .as_ref()
                            .map(|media| self.scrub_handler(view.id.clone(), media.item.clone()));
                        let interaction = MediaNodeInteraction {
                            frames,
                            hover_fraction: self.hover_fraction(&view.id),
                            on_scrub,
                            on_play: None,
                        };
                        media_nodes::body(view, zoom, poster, duration, None, interaction, cx)
                    }
                }
            }
            NodeKind::Audio => {
                let player = self
                    .playback
                    .borrow()
                    .as_ref()
                    .filter(|playback| playback.node.as_str() == view.id.as_str())
                    .map(|playback| playback.player.clone());
                match player {
                    Some(NodePlaybackPlayer::Audio(player)) => {
                        self.audio_playback_body(player, view, zoom)
                    }
                    Some(NodePlaybackPlayer::Video(_)) | None => {
                        let (peaks, duration) = view.media.as_ref().map_or((None, None), |media| {
                            let extractor = self.extractor.read(cx);
                            (
                                extractor.peaks(&media.item),
                                extractor.duration(&media.item),
                            )
                        });
                        let interaction = MediaNodeInteraction {
                            on_play: self.playback_action.clone(),
                            ..MediaNodeInteraction::default()
                        };
                        media_nodes::body(view, zoom, None, duration, peaks, interaction, cx)
                    }
                }
            }
            NodeKind::Scene => {
                if view.node_type.contains("truman") {
                    truman_map::body(view, cx)
                } else {
                    scene_nodes::body(view, cx)
                }
            }
            NodeKind::Text | NodeKind::Llm | NodeKind::Other => basic::body(view, cx),
            NodeKind::Group => div().into_any_element(),
        }
    }

    fn image_body(
        &self,
        view: &NodeViewModel,
        zoom: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(media) = &view.media else {
            return basic::image_placeholder(view, cx);
        };
        let aspect = self.locked_aspect(media, zoom, window, cx);
        let padding = f32::from(cx.global::<AppTheme>().style.space.node_padding);
        let (width, height) = image_frame_size_for(aspect, zoom, media_world_width(media, padding));
        div()
            .w_full()
            .flex_shrink_0()
            .child(self.media_frame(&view.id, media, (width, height), zoom, window, cx))
            .into_any_element()
    }

    fn playback_body(
        &self,
        player: Entity<VideoPlayer>,
        view: &NodeViewModel,
        zoom: f32,
    ) -> AnyElement {
        let aspect = view.media.as_ref().and_then(|media| media.aspect);
        let (_, height) = image_frame_size_for(aspect, zoom, IMAGE_WORLD_WIDTH);
        let weak = player.downgrade();
        div()
            .relative()
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                let size = bounds.size;
                let scale = window.scale_factor();
                let weak = weak.clone();
                window.defer(cx, move |_window, cx| {
                    let Some(player) = weak.upgrade() else {
                        return;
                    };
                    let width = (size.width.as_f32() * scale).floor().max(1.);
                    let height = (size.height.as_f32() * scale).floor().max(1.);
                    let (Ok(width), Ok(height)) =
                        (u32::try_from(width as u64), u32::try_from(height as u64))
                    else {
                        return;
                    };
                    player.update(cx, |player, cx| {
                        player.set_display_size(Some(PixelSize(width, height)), cx);
                    });
                });
            })
            .child(player)
            .into_any_element()
    }

    fn audio_playback_body(
        &self,
        player: Entity<AudioPlayer>,
        _view: &NodeViewModel,
        _zoom: f32,
    ) -> AnyElement {
        div()
            .w_full()
            .flex_shrink_0()
            .child(player)
            .into_any_element()
    }

    fn locked_aspect(
        &self,
        media: &NodeMedia,
        zoom: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<f32> {
        let padding = f32::from(cx.global::<AppTheme>().style.space.node_padding);
        cached_image_aspect(
            self.thumbnails.read(cx),
            media,
            zoom,
            padding,
            window.scale_factor(),
        )
    }

    fn media_frame(
        &self,
        id: &app::NodeId,
        media: &NodeMedia,
        frame_size: (f32, f32),
        zoom: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> MediaFrame {
        let (width, height) = frame_size;
        let radius = media_radius(cx.global::<AppTheme>(), zoom);
        MediaFrame::new(
            ElementId::NamedChild(
                Arc::new(ElementId::Name(
                    format!("node-media-{}", id.as_str()).into(),
                )),
                "frame".into(),
            ),
            media.item.source().clone(),
        )
        .asset_type(app::AssetType::Image)
        .fit(MediaFit::Contain)
        .aspect(Some(width / height))
        .corner_radius(radius)
        .presentation(self.image_presentation(media, width, height, window, cx))
    }

    fn image_presentation(
        &self,
        media: &NodeMedia,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> ThumbnailPresentation {
        let request = ThumbnailRequest::new(
            media.item.clone(),
            size(px(width), px(height)),
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        self.thumbnails.read(cx).presentation(&request)
    }

    fn controls(&self, view: &NodeViewModel, is_group: bool, cx: &mut App) -> AnyElement {
        if is_group {
            return div().flex_none().into_any_element();
        }
        let theme = cx.global::<AppTheme>().clone();
        let enabled = self.actions.is_some();
        let target = app::NodeId::parse(view.id.as_str()).ok();
        let label = display_title(view);
        let name = label.as_ref();
        let hold_label = t!("node.action.remove", name = name).into_owned();
        let disabled_reason = if view.running {
            Some(t!("node.action.running_disabled").into_owned())
        } else if !view.deletable {
            Some(t!("node.action.unavailable").into_owned())
        } else {
            None
        };
        let remove_enabled = enabled && disabled_reason.is_none() && target.is_some();
        let refresh = self.action_button(
            view,
            NodeCardAction::Refresh,
            Icon::new(concept(Concept::Retry)),
            t!("node.action.refresh").into_owned(),
        );
        let more = self.action_button(
            view,
            NodeCardAction::More,
            Icon::new(concept(Concept::More)),
            t!("node.action.more").into_owned(),
        );
        let hold = {
            let actions = self.actions.clone();
            let node = target.clone();
            let mut button = HoldToConfirmButton::new(
                ElementId::Name(format!("node-remove-{}", view.id.as_str()).into()),
                hold_label.clone(),
            )
            .with_size(gpui_kit::component::Size::XSmall)
            .icon(Icon::new(concept(Concept::Delete)))
            .disabled(!remove_enabled);
            if let (Some(actions), Some(node)) = (actions, node) {
                button = button.on_confirm(move |window, cx| {
                    actions(NodeCardAction::Remove, &node, window, cx);
                });
            }
            button
        };
        v_flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        local_text(TypographyRole::Caption, cx)
                            .flex_shrink_0()
                            .truncate()
                            .child(t!("node.port.input")),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(refresh)
                            .child(more),
                    )
                    .child(
                        local_text(TypographyRole::Caption, cx)
                            .flex_shrink_0()
                            .truncate()
                            .child(t!("node.port.output")),
                    ),
            )
            .child(div().w_full().min_w_0().child(hold))
            .when_some(disabled_reason, |column, reason| {
                column.child(
                    local_text(TypographyRole::Caption, cx)
                        .w_full()
                        .truncate()
                        .child(reason),
                )
            })
            .into_any_element()
    }

    fn action_button(
        &self,
        view: &NodeViewModel,
        action: NodeCardAction,
        icon: Icon,
        label: String,
    ) -> AnyElement {
        let actions = self.actions.clone();
        let node = app::NodeId::parse(view.id.as_str()).ok();
        let enabled = actions.is_some() && node.is_some();
        let mut button = crate::design::IconButton::new(
            ElementId::Name(
                format!(
                    "node-action-{}-{}",
                    match action {
                        NodeCardAction::Refresh => "refresh",
                        NodeCardAction::Remove => "remove",
                        NodeCardAction::More => "more",
                    },
                    view.id.as_str()
                )
                .into(),
            ),
            icon,
            label,
        )
        .xsmall()
        .variant(crate::design::IconButtonVariant::Ghost)
        .disabled(!enabled);
        if let (Some(actions), Some(node)) = (actions, node) {
            button = button.on_click(move |_, window, cx| {
                actions(action, &node, window, cx);
            });
        }
        button.into_any_element()
    }
}

pub(crate) const IMAGE_WORLD_WIDTH: f32 = 220.0;
pub(crate) const IMAGE_MIN_HEIGHT: f32 = 124.0;
pub(crate) const IMAGE_MAX_HEIGHT: f32 = 293.0;
pub(crate) const CARD_WIDTH_REMS: f32 = 13.75;
pub(crate) const SIMPLIFIED_CARD_WIDTH_REMS: f32 = 10.0;

#[cfg(test)]
pub(crate) fn image_frame_size(aspect: Option<f32>, zoom: f32) -> (f32, f32) {
    image_frame_size_for(aspect, zoom, IMAGE_WORLD_WIDTH)
}

pub(crate) fn image_frame_size_for(aspect: Option<f32>, zoom: f32, world_width: f32) -> (f32, f32) {
    let world_width = world_width.clamp(1.0, IMAGE_WORLD_WIDTH);
    let height = match aspect.filter(|value| value.is_finite() && *value > 0.0) {
        Some(aspect) => (world_width / aspect).clamp(IMAGE_MIN_HEIGHT, IMAGE_MAX_HEIGHT),
        None => IMAGE_MIN_HEIGHT,
    };
    (world_width * zoom, height * zoom)
}

pub(crate) fn image_request(
    media: &NodeMedia,
    zoom: f32,
    padding: f32,
    scale: f32,
) -> ThumbnailRequest {
    let (width, height) =
        image_frame_size_for(media.aspect, zoom, media_world_width(media, padding));
    ThumbnailRequest::new(
        media.item.clone(),
        size(px(width), px(height)),
        scale,
        MediaFit::Contain,
        DecodeTier::Thumbnail,
    )
}

pub(crate) fn cached_image_aspect(
    cache: &MediaCache,
    media: &NodeMedia,
    zoom: f32,
    padding: f32,
    scale: f32,
) -> Option<f32> {
    cache
        .presentation(&image_request(media, zoom, padding, scale))
        .image_metadata()
        .map(|metadata| {
            let (width, height) = metadata.dimensions();
            width as f32 / height.max(1) as f32
        })
        .or(media.aspect)
}

pub(crate) fn media_radius(theme: &AppTheme, zoom: f32) -> Pixels {
    let card = f32::from(theme.style.radius.md);
    let padding = f32::from(theme.style.space.node_padding);
    let floor = f32::from(theme.style.radius.sm);
    px((card - padding).max(floor) * zoom)
}

pub(crate) fn media_world_width(media: &NodeMedia, padding: f32) -> f32 {
    media
        .outer_width
        .map(|outer| (outer - padding * 2.0).clamp(1.0, IMAGE_WORLD_WIDTH))
        .unwrap_or(IMAGE_WORLD_WIDTH)
}

pub(crate) fn display_title(view: &NodeViewModel) -> SharedString {
    if view.title_is_default {
        let key = nodes::classify_node(&view.node_type).label_key();
        SharedString::from(t!(key).into_owned())
    } else {
        view.title.clone()
    }
}

pub(crate) fn local_text(role: TypographyRole, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    typography(div(), role, theme.style.default_size, cx).text_color(theme.colors.text.muted)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px,
    };
    use theme::{Category, ThemePreference, ThemeRegistry};

    use super::{image_frame_size, media_radius};
    use crate::canvas::nodes::media_nodes::{self, MediaNodeInteraction};
    use crate::canvas::projection::{NodeMedia, NodeViewModel};
    use crate::design::media::frame::{MediaItem, MediaSource, MediaState};
    use crate::design::status::StatusTone;

    fn media_view(node_type: &str, asset_type: app::AssetType, aspect: f32) -> NodeViewModel {
        let id = format!("{node_type}-probe");
        NodeViewModel {
            id: app::NodeId::parse(&id).expect("node id"),
            node_type: node_type.to_owned().into(),
            title: "Probe".into(),
            summary: gpui_kit::SharedString::default(),
            detail_meta: None,
            run_state: None,
            quote_label: None,
            category: Category::Tool,
            status: StatusTone::Neutral,
            generation: None,
            media: Some(NodeMedia {
                item: MediaItem::new(
                    format!("{node_type}-item"),
                    "Probe",
                    asset_type,
                    MediaSource::Placeholder(MediaState::Loading),
                ),
                aspect: Some(aspect),
                has_result: true,
                outer_width: None,
            }),
            revision: 0,
            running: false,
            deletable: true,
            title_is_default: false,
        }
    }

    struct MediaWidthProbe {
        video: NodeViewModel,
        audio: NodeViewModel,
    }

    impl Render for MediaWidthProbe {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("media-probe-root")
                .size_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().w(px(120.)).child(media_nodes::body(
                    &self.video,
                    0.56,
                    None,
                    Some(Duration::from_secs(12)),
                    None,
                    MediaNodeInteraction::default(),
                    cx,
                )))
                .child(div().w(px(120.)).child(media_nodes::body(
                    &self.audio,
                    0.56,
                    None,
                    Some(Duration::from_secs(12)),
                    None,
                    MediaNodeInteraction::default(),
                    cx,
                )))
        }
    }

    fn install_theme(cx: &mut gpui_kit::App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    #[gpui_kit::test]
    fn media_bodies_fill_the_card_content_width(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| MediaWidthProbe {
            video: media_view("video", app::AssetType::Video, 16. / 9.),
            audio: media_view("audio", app::AssetType::Audio, 16. / 9.),
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("node-media-hover-video-probe")
                    .bounds()
                    .size
                    .width,
                px(120.)
            );
            assert_eq!(
                window.find("node-audio-audio-probe").bounds().size.width,
                px(120.)
            );
        });
    }

    #[test]
    fn media_radius_is_never_larger_than_the_card_radius() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let card = f32::from(theme.style.radius.md) * 0.56;
        let radius = f32::from(media_radius(&theme, 0.56));
        assert!(radius <= card);
        assert!(radius > 0.);
    }

    #[test]
    fn image_frame_geometry_uses_oriented_dimensions_and_clamps() {
        let wide = image_frame_size(Some(16.0 / 9.0), 1.0);
        assert_eq!(wide, (220.0, 124.0));
        let square = image_frame_size(Some(1.0), 1.0);
        assert_eq!(square, (220.0, 220.0));
        let tall = image_frame_size(Some(3.0 / 4.0), 1.0);
        assert_eq!(tall, (220.0, 293.0));
        let extreme_wide = image_frame_size(Some(3.0), 1.0);
        assert_eq!(extreme_wide, (220.0, 124.0));
        let extreme_tall = image_frame_size(Some(0.5), 1.0);
        assert_eq!(extreme_tall, (220.0, 293.0));
        assert_eq!(image_frame_size(None, 1.0), (220.0, 124.0));
        assert_eq!(image_frame_size(Some(0.0), 1.0), (220.0, 124.0));
        assert_eq!(image_frame_size(Some(f32::NAN), 1.0), (220.0, 124.0));
        let zoomed = image_frame_size(Some(16.0 / 9.0), 0.56);
        assert!((zoomed.0 - 220.0 * 0.56).abs() < 1e-4);
        assert!((zoomed.1 - 124.0 * 0.56).abs() < 1e-4);
    }
}
