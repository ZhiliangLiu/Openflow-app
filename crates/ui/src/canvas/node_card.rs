use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::nodes::{self, NodeKind};
use crate::canvas::projection::{NodeViewModel, ZoomTier};
use crate::shell::root::control_size;

const THUMBNAIL_CACHE_CAPACITY: usize = 64;
const THUMBNAIL_BUCKET_PX: u16 = 160;
const THUMBNAIL_HEIGHT_PX: f32 = 120.0;
const CARD_WIDTH_PX: f32 = 220.0;
const SIMPLIFIED_CARD_WIDTH_PX: f32 = 160.0;
const COLOR_BLOCK_WIDTH_PX: f32 = 120.0;
const COLOR_BLOCK_HEIGHT_PX: f32 = 60.0;
const STATUS_DOT_PX: f32 = 8.0;
const PORT_DOT_PX: f32 = 6.0;
const STATUS_PULSE_MILLIS: u64 = 1400;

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

    fn schedule_flush(&self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            if let Err(error) = weak.update(cx, |cache, _| cache.flush_visibility()) {
                logging::warn!(reason = ?error, "thumbnail visibility flush failed");
            }
        });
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

#[derive(Clone)]
pub struct NodeCardRenderer {
    pub thumbnails: Entity<ThumbnailCache>,
    project_root: Option<PathBuf>,
    actions: Option<NodeCardActionHandler>,
}

impl NodeCardRenderer {
    pub fn new(thumbnails: Entity<ThumbnailCache>) -> Self {
        Self {
            thumbnails,
            project_root: None,
            actions: None,
        }
    }

    pub fn with_project_root(mut self, project_root: PathBuf) -> Self {
        self.project_root = Some(project_root);
        self
    }

    pub fn set_project_root(&mut self, project_root: Option<PathBuf>) {
        self.project_root = project_root;
    }

    pub fn with_actions(mut self, actions: NodeCardActionHandler) -> Self {
        self.actions = Some(actions);
        self
    }

    pub fn render_card(
        &self,
        view: &NodeViewModel,
        tier: ZoomTier,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let kind = nodes::classify_node(&view.node_type);
        let app_theme = cx.global::<theme::AppTheme>();
        let radius = px(f32::from(app_theme.style.radius.md));
        let muted = app_theme.colors.text.muted;
        let status_color = run_state_color(app_theme, view.run_state.as_ref());
        match tier {
            ZoomTier::ColorBlock => div()
                .w(px(COLOR_BLOCK_WIDTH_PX))
                .h(px(COLOR_BLOCK_HEIGHT_PX))
                .rounded(radius)
                .bg(status_color)
                .into_any_element(),
            ZoomTier::SimplifiedCard => h_flex()
                .w(px(SIMPLIFIED_CARD_WIDTH_PX))
                .min_w_0()
                .overflow_hidden()
                .gap_1()
                .items_center()
                .p_2()
                .child(status_dot(view, status_color))
                .child(Icon::new(kind.icon()).small().text_color(muted))
                .child(Label::new(view.title.clone()).text_sm().whitespace_nowrap())
                .into_any_element(),
            ZoomTier::Full => self.full_card(view, kind, window, cx),
        }
    }

    fn full_card(
        &self,
        view: &NodeViewModel,
        kind: NodeKind,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<theme::AppTheme>();
        let radius = px(f32::from(theme.style.radius.md));
        let muted = theme.colors.text.muted;
        let foreground = theme.colors.text.primary;
        let port = theme.colors.canvas.port;
        let status_color = run_state_color(theme, view.run_state.as_ref());
        let status_opacity = run_state_pulses(view.run_state.as_ref());
        let type_label = kind.label_key().map(|key| t!(key).into_owned());
        let run_label = run_state_label(view.run_state.as_ref());
        let is_group = matches!(kind, NodeKind::Group);
        let is_result_unknown = matches!(
            view.run_state.as_ref(),
            Some(app::NodeRunState::ResultUnknown { .. })
        );
        let body = if is_group {
            None
        } else {
            Some(nodes::render_node_body(
                &view.node_type,
                view,
                ZoomTier::Full,
                cx,
            ))
        };
        let thumbnail = if matches!(kind, NodeKind::Image) && view.has_image {
            self.thumbnail(view, window, cx)
        } else {
            None
        };
        let card = v_flex()
            .w(px(CARD_WIDTH_PX))
            .min_w_0()
            .gap_2()
            .p_2()
            .rounded(radius)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .when(!is_group, |row| {
                        row.child(status_dot_with(
                            view,
                            status_color,
                            status_opacity,
                            STATUS_DOT_PX,
                        ))
                    })
                    .child(Icon::new(kind.icon()).small().text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                Label::new(view.title.clone())
                                    .text_sm()
                                    .text_color(foreground)
                                    .whitespace_nowrap(),
                            )
                            .when_some(type_label, |title, label| {
                                title.child(
                                    Label::new(label)
                                        .text_xs()
                                        .text_color(muted)
                                        .whitespace_nowrap(),
                                )
                            }),
                    )
                    .when(!is_group, |row| row.child(self.actions(view, cx))),
            )
            .when_some(thumbnail, |card, thumbnail| card.child(thumbnail))
            .when_some(body, |card, body| card.child(body))
            .when_some(run_label, |card, label| {
                card.child(Label::new(label).text_xs().text_color(status_color))
            })
            .when(is_result_unknown, |card| {
                card.child(
                    Label::new(t!("node.run.result_unknown_body").to_string())
                        .text_xs()
                        .text_color(muted),
                )
            })
            .when(!is_group, |card| card.child(port_row(port, muted)));
        card.into_any_element()
    }

    fn actions(&self, view: &NodeViewModel, cx: &mut App) -> AnyElement {
        let size = control_size(cx);
        let refresh = t!("node.action.refresh").to_string();
        let remove = t!("node.action.remove").to_string();
        let more = t!("node.action.more").to_string();
        let id = view.id.as_str().to_owned();
        let node_id = view.id.clone();
        let refresh_actions = self.actions.clone();
        let remove_node_id = node_id.clone();
        let remove_actions = self.actions.clone();
        let more_node_id = node_id.clone();
        let more_actions = self.actions.clone();
        h_flex()
            .flex_none()
            .gap_0p5()
            .items_center()
            .child(
                Button::new(SharedString::from(format!("node-refresh-{id}")))
                    .ghost()
                    .with_size(size)
                    .icon(Icon::new(IconName::RefreshCw))
                    .accessibility_label(refresh.clone())
                    .tooltip(refresh)
                    .on_click(move |_, window, cx| {
                        if let Some(actions) = &refresh_actions {
                            actions(NodeCardAction::Refresh, &node_id, window, cx);
                        }
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("node-remove-{id}")))
                    .ghost()
                    .with_size(size)
                    .icon(Icon::new(IconName::Delete))
                    .accessibility_label(remove.clone())
                    .tooltip(remove)
                    .on_click(move |_, window, cx| {
                        if let Some(actions) = &remove_actions {
                            actions(NodeCardAction::Remove, &remove_node_id, window, cx);
                        }
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("node-more-{id}")))
                    .ghost()
                    .with_size(size)
                    .icon(Icon::new(IconName::Ellipsis))
                    .accessibility_label(more.clone())
                    .tooltip(more)
                    .on_click(move |_, window, cx| {
                        if let Some(actions) = &more_actions {
                            actions(NodeCardAction::More, &more_node_id, window, cx);
                        }
                    }),
            )
            .into_any_element()
    }

    fn thumbnail(
        &self,
        view: &NodeViewModel,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let image_key = view.image_key.clone()?;
        let path = resolve_thumbnail_path(self.project_root.as_deref(), &image_key)?;
        let key = ThumbnailKey {
            path: SharedString::from(path.to_string_lossy().into_owned()),
            revision_tag: image_key.clone(),
            bucket_px: THUMBNAIL_BUCKET_PX,
        };
        let cached = self.thumbnails.read(cx).peek(&key);
        let cache = self.thumbnails.clone();
        let request_key = key.clone();
        window.defer(cx, move |_, cx| {
            cache.update(cx, |cache, cx| {
                if cache.mark_visible(request_key.clone()) {
                    cache.schedule_flush(cx);
                }
                let _image = cache.request(request_key, path, cx);
            });
        });
        let image = cached?;
        let radius = px(f32::from(cx.global::<theme::AppTheme>().style.radius.sm));
        Some(
            img(ImageSource::Render(image))
                .w_full()
                .h(px(THUMBNAIL_HEIGHT_PX))
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
        )
    }
}

fn status_dot(view: &NodeViewModel, color: Hsla) -> AnyElement {
    status_dot_with(
        view,
        color,
        run_state_pulses(view.run_state.as_ref()),
        STATUS_DOT_PX,
    )
}

fn status_dot_with(view: &NodeViewModel, color: Hsla, opacity: f32, size: f32) -> AnyElement {
    let dot = div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(color)
        .opacity(opacity);
    if opacity < 0.99 {
        dot.with_animation(
            SharedString::from(format!("node-status-{}", view.id.as_str())),
            Animation::new(Duration::from_millis(STATUS_PULSE_MILLIS))
                .repeat()
                .with_easing(|delta| 1.0 - (delta * 2.0 - 1.0).abs()),
            move |dot, delta| dot.opacity(0.35 + 0.65 * delta),
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}

fn port_row(port: Hsla, muted: Hsla) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            h_flex().gap_1().items_center().child(port_dot(port)).child(
                Label::new(t!("node.port.input"))
                    .text_xs()
                    .text_color(muted),
            ),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    Label::new(t!("node.port.output"))
                        .text_xs()
                        .text_color(muted),
                )
                .child(port_dot(port)),
        )
        .into_any_element()
}

fn port_dot(color: Hsla) -> AnyElement {
    div()
        .flex_none()
        .size(px(PORT_DOT_PX))
        .rounded_full()
        .bg(color)
        .into_any_element()
}

fn run_state_pulses(state: Option<&app::NodeRunState>) -> f32 {
    match state {
        Some(app::NodeRunState::Running { .. }) => 0.35,
        _ => 1.0,
    }
}

fn run_state_color(theme: &theme::AppTheme, state: Option<&app::NodeRunState>) -> Hsla {
    let colors = &theme.colors;
    match state {
        Some(app::NodeRunState::Running { .. }) => colors.accent.default,
        Some(app::NodeRunState::Succeeded) => colors.status.success,
        Some(app::NodeRunState::Failed(_)) => colors.status.danger,
        Some(app::NodeRunState::ResultUnknown { .. }) | Some(app::NodeRunState::Blocked) => {
            colors.status.warning
        }
        Some(app::NodeRunState::Waiting)
        | Some(app::NodeRunState::Cancelled)
        | Some(app::NodeRunState::Skipped)
        | None => colors.text.muted,
        _ => colors.text.muted,
    }
}

fn run_state_label(state: Option<&app::NodeRunState>) -> Option<SharedString> {
    match state {
        Some(app::NodeRunState::Running { progress, .. }) => {
            let progress_text = progress.as_ref().and_then(|progress| {
                let completed = progress.completed()?;
                let total = progress.total()?;
                Some(
                    t!(
                        "node.run.generating_progress",
                        done = completed,
                        total = total
                    )
                    .into_owned(),
                )
            });
            Some(match progress_text {
                Some(text) => SharedString::from(text),
                None => t!("node.run.running").into_owned().into(),
            })
        }
        Some(app::NodeRunState::ResultUnknown { .. }) => {
            Some(t!("node.run.result_unknown").into_owned().into())
        }
        Some(app::NodeRunState::Failed(_)) => Some(t!("node.run.failed").into_owned().into()),
        Some(app::NodeRunState::Blocked) => Some(t!("node.run.blocked").into_owned().into()),
        Some(app::NodeRunState::Waiting)
        | Some(app::NodeRunState::Succeeded)
        | Some(app::NodeRunState::Cancelled)
        | Some(app::NodeRunState::Skipped)
        | None => None,
        _ => None,
    }
}

fn resolve_thumbnail_path(project_root: Option<&Path>, image_key: &str) -> Option<PathBuf> {
    if image_key.is_empty() {
        return None;
    }
    if let Some(rest) = image_key.strip_prefix("file://") {
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(PathBuf::from(path));
    }
    if image_key.contains("://") {
        return None;
    }
    let path = Path::new(image_key);
    if path.is_absolute() {
        return Some(path.to_path_buf());
    }
    project_root.map(|root| root.join(path))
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
    use std::path::{Path, PathBuf};

    use super::{ThumbnailCache, ThumbnailKey, resolve_thumbnail_path};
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
    fn thumbnail_paths_resolve_against_the_project_root() {
        let root = Path::new("/workspace/project");
        assert_eq!(
            resolve_thumbnail_path(Some(root), "assets/node/image.png"),
            Some(PathBuf::from("/workspace/project/assets/node/image.png"))
        );
        assert_eq!(
            resolve_thumbnail_path(Some(root), "/tmp/image.png"),
            Some(PathBuf::from("/tmp/image.png"))
        );
        assert_eq!(
            resolve_thumbnail_path(Some(root), "file://localhost/tmp/image.png"),
            Some(PathBuf::from("/tmp/image.png"))
        );
        assert_eq!(
            resolve_thumbnail_path(Some(root), "https://example.com/image.png"),
            None
        );
        assert_eq!(resolve_thumbnail_path(None, "assets/image.png"), None);
        assert_eq!(resolve_thumbnail_path(Some(root), ""), None);
    }
}
