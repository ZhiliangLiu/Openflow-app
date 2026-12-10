use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use app::AppHandle;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::nodes::{
    self, NodeKind, basic, generation, media_nodes, scene_nodes, truman_map,
};
use crate::canvas::projection::{COLOR_BLOCK_SIZE, NodeMedia, NodeViewModel, ZoomTier};
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache as MediaCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaSource};
use crate::design::media::generation::GenerationStatus;
use crate::design::status::StatusDot;
use crate::design::typography;
use crate::design::HoldToConfirmButton;

const THUMBNAIL_CACHE_CAPACITY: usize = 64;
const WORLD_UNITS_PER_REM: f32 = 16.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: SharedString,
    pub revision_tag: SharedString,
    pub bucket_px: u16,
}

struct ThumbnailEntry {
    image: Arc<RenderImage>,
    bytes: usize,
}

pub struct ThumbnailCache {
    capacity: usize,
    max_bytes: usize,
    bytes_used: usize,
    entries: HashMap<ThumbnailKey, ThumbnailEntry>,
    order: Vec<ThumbnailKey>,
    visible: HashSet<ThumbnailKey>,
    seen: HashSet<ThumbnailKey>,
    failed: HashSet<ThumbnailKey>,
    pending: HashMap<ThumbnailKey, Task<()>>,
    flush_scheduled: bool,
}

impl ThumbnailCache {
    pub fn new(max_bytes: usize) -> Self {
        Self::with_capacity(max_bytes, THUMBNAIL_CACHE_CAPACITY)
    }

    pub fn with_capacity(max_bytes: usize, capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            max_bytes: max_bytes.max(1),
            bytes_used: 0,
            entries: HashMap::new(),
            order: Vec::new(),
            visible: HashSet::new(),
            seen: HashSet::new(),
            failed: HashSet::new(),
            pending: HashMap::new(),
            flush_scheduled: false,
        }
    }

    pub fn peek(&self, key: &ThumbnailKey) -> Option<Arc<RenderImage>> {
        self.entries.get(key).map(|entry| Arc::clone(&entry.image))
    }

    pub fn request(
        &mut self,
        key: ThumbnailKey,
        source_path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        if let Some(image) = self.peek(&key) {
            self.record_hit(&key);
            return Some(image);
        }
        if self.pending.contains_key(&key) || self.failed.contains(&key) {
            return None;
        }
        let bucket = u32::from(key.bucket_px.max(1));
        let decode_key = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_spawn(async move { decode_thumbnail(&source_path, bucket) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |cache, cx| {
                    cache.pending.remove(&decode_key);
                    match decoded {
                        Some((image, bytes)) => {
                            cache.store(decode_key, image, bytes);
                            cx.notify();
                        }
                        None => {
                            cache.failed.insert(decode_key);
                        }
                    }
                });
            }
        });
        self.pending.insert(key, task);
        None
    }

    pub fn mark_visible(&mut self, key: ThumbnailKey) -> bool {
        self.seen.insert(key);
        if self.flush_scheduled {
            false
        } else {
            self.flush_scheduled = true;
            true
        }
    }

    pub fn flush_visibility(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.pending.retain(|key, _| seen.contains(key));
        self.failed.retain(|key| seen.contains(key));
        self.visible = seen;
        self.flush_scheduled = false;
    }

    pub fn bytes_used(&self) -> usize {
        self.bytes_used
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn record_hit(&mut self, key: &ThumbnailKey) {
        if let Some(position) = self.order.iter().position(|candidate| candidate == key) {
            self.order.remove(position);
        }
        self.order.push(key.clone());
    }

    fn store(&mut self, key: ThumbnailKey, image: Arc<RenderImage>, bytes: usize) {
        self.failed.remove(&key);
        if let Some(previous) = self
            .entries
            .insert(key.clone(), ThumbnailEntry { image, bytes })
        {
            self.bytes_used = self.bytes_used.saturating_sub(previous.bytes);
        }
        self.record_hit(&key);
        self.bytes_used = self.bytes_used.saturating_add(bytes);
        self.evict();
    }

    fn evict(&mut self) {
        while self.entries.len() > self.capacity || self.bytes_used > self.max_bytes {
            let candidate = self
                .order
                .iter()
                .find(|key| !self.visible.contains(*key))
                .cloned()
                .or_else(|| self.order.first().cloned());
            let Some(candidate) = candidate else {
                break;
            };
            self.order.retain(|key| key != &candidate);
            if let Some(entry) = self.entries.remove(&candidate) {
                self.bytes_used = self.bytes_used.saturating_sub(entry.bytes);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeCardAction {
    Refresh,
    Remove,
    More,
}

pub type NodeCardActionHandler = Rc<dyn Fn(NodeCardAction, &app::NodeId, &mut Window, &mut App)>;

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
pub struct NodeCardRenderer {
    thumbnails: Entity<MediaCache>,
    app: AppHandle,
    focus: FocusHandle,
    actions: Option<NodeCardActionHandler>,
}

impl NodeCardRenderer {
    pub fn new(thumbnails: Entity<MediaCache>, app: AppHandle, focus: FocusHandle) -> Self {
        Self {
            thumbnails,
            app,
            focus,
            actions: None,
        }
    }

    pub fn with_actions(mut self, actions: NodeCardActionHandler) -> Self {
        self.actions = Some(actions);
        self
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
                        .child(Icon::new(icon.clone()).xsmall().text_color(color))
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
        let controls = if reveal {
            self.controls(view, is_group, cx)
        } else {
            div().flex_none().into_any_element()
        };
        let footer_height = footer_height(&theme);
        let radius = px(f32::from(theme.style.radius.md) * zoom);
        v_flex()
            .id(ElementId::Name(format!("node-card-{id}").into()))
            .w(rems(CARD_WIDTH_REMS))
            .min_w_0()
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
                card.child(self.body(view, kind, zoom, window, cx)).child(
                    div()
                        .flex_none()
                        .w_full()
                        .min_w_0()
                        .h(rems(footer_height / WORLD_UNITS_PER_REM))
                        .child(controls),
                )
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
                    Some(self.media_frame(&view.id, media, width, height, window, cx))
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
            NodeKind::Video => media_nodes::body(view, cx),
            NodeKind::Audio => media_nodes::body(view, cx),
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
            .w(px(width))
            .flex_shrink_0()
            .child(self.media_frame(&view.id, media, width, height, window, cx))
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
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> MediaFrame {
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

pub(crate) fn media_world_width(media: &NodeMedia, padding: f32) -> f32 {
    media
        .outer_width
        .map(|outer| (outer - padding * 2.0).clamp(1.0, IMAGE_WORLD_WIDTH))
        .unwrap_or(IMAGE_WORLD_WIDTH)
}

fn footer_height(theme: &AppTheme) -> f32 {
    let metrics = theme.style.size_metrics(gpui_kit::component::Size::XSmall);
    let caption = theme
        .style
        .typography(TypographyRole::Caption, theme.style.default_size)
        .line_height;
    f32::from(metrics.button_height) * 2.0
        + f32::from(theme.style.space.control_gap) * 2.0
        + f32::from(caption)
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

fn decode_thumbnail(path: &Path, bucket: u32) -> Option<(Arc<RenderImage>, usize)> {
    let image = image::open(path).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let scale = (bucket as f32 / width.max(height) as f32).min(1.0);
    let target_width = ((width as f32 * scale).round() as u32).max(1);
    let target_height = ((height as f32 * scale).round() as u32).max(1);
    let mut buffer = if scale < 1.0 {
        image::imageops::resize(
            &image,
            target_width,
            target_height,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bytes = buffer.as_raw().len();
    let frame = image::Frame::new(buffer);
    Some((Arc::new(RenderImage::new(vec![frame])), bytes))
}

#[cfg(test)]
mod tests {
    use super::{ThumbnailCache, ThumbnailKey, image_frame_size};
    use gpui_kit::{RenderImage, SharedString};

    fn key(name: &str) -> ThumbnailKey {
        ThumbnailKey {
            path: SharedString::from(name.to_owned()),
            revision_tag: SharedString::from(name.to_owned()),
            bucket_px: 64,
        }
    }

    fn image() -> std::sync::Arc<RenderImage> {
        std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(2, 2),
        )]))
    }

    #[test]
    fn lru_eviction_drops_the_least_recently_used_entry() {
        let mut cache = ThumbnailCache::with_capacity(usize::MAX, 2);
        let first = key("first");
        let second = key("second");
        let third = key("third");
        cache.store(first.clone(), image(), 16);
        cache.store(second.clone(), image(), 16);
        cache.record_hit(&first);
        cache.store(third.clone(), image(), 16);
        assert!(cache.peek(&first).is_some());
        assert!(cache.peek(&second).is_none());
        assert!(cache.peek(&third).is_some());
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.bytes_used(), 32);
    }

    #[test]
    fn eviction_prefers_entries_outside_the_visible_set() {
        let mut cache = ThumbnailCache::with_capacity(usize::MAX, 2);
        let first = key("first");
        let second = key("second");
        let third = key("third");
        cache.store(first.clone(), image(), 16);
        cache.store(second.clone(), image(), 16);
        cache.visible.insert(first.clone());
        cache.store(third.clone(), image(), 16);
        assert!(cache.peek(&first).is_some());
        assert!(cache.peek(&second).is_none());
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
