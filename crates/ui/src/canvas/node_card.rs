use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::projection::{NodeViewModel, ZoomTier};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: SharedString,
    pub revision_tag: SharedString,
    pub bucket_px: u16,
}

pub struct ThumbnailCache {
    max_bytes: usize,
    bytes_used: usize,
    entries: HashMap<ThumbnailKey, (Arc<Image>, usize)>,
    order: Vec<ThumbnailKey>,
    visible: HashSet<ThumbnailKey>,
    pending: HashSet<ThumbnailKey>,
}

impl ThumbnailCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1),
            bytes_used: 0,
            entries: HashMap::new(),
            order: Vec::new(),
            visible: HashSet::new(),
            pending: HashSet::new(),
        }
    }

    pub fn request(
        &mut self,
        key: ThumbnailKey,
        source_path: std::path::PathBuf,
        in_viewport: bool,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Image>> {
        if in_viewport {
            self.visible.insert(key.clone());
        }
        if let Some((image, _)) = self.entries.get(&key) {
            return Some(Arc::clone(image));
        }
        if self.pending.contains(&key) {
            return None;
        }
        self.pending.insert(key.clone());
        let source = source_path;
        let bucket = key.bucket_px;
        let decode_key = key.clone();
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_spawn(async move { decode_thumbnail(&source, bucket) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |cache, cx| {
                    cache.pending.remove(&decode_key);
                    if let Some(bytes) = decoded {
                        let cost = bytes.len();
                        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
                        cache.entries.insert(decode_key.clone(), (image, cost));
                        cache.order.push(decode_key);
                        cache.bytes_used = cache.bytes_used.saturating_add(cost);
                        cache.evict();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    pub fn mark_visible(&mut self, visible_keys: &HashSet<ThumbnailKey>) {
        self.visible = visible_keys.clone();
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

    fn evict(&mut self) {
        while self.bytes_used > self.max_bytes {
            let Some(key) = self
                .order
                .iter()
                .find(|key| !self.visible.contains(*key))
                .cloned()
                .or_else(|| self.order.first().cloned())
            else {
                break;
            };
            self.order.retain(|candidate| candidate != &key);
            if let Some((_, cost)) = self.entries.remove(&key) {
                self.bytes_used = self.bytes_used.saturating_sub(cost);
            }
        }
    }
}

#[derive(Clone)]
pub struct NodeCardRenderer {
    pub thumbnails: Entity<ThumbnailCache>,
}

impl NodeCardRenderer {
    pub fn new(thumbnails: Entity<ThumbnailCache>) -> Self {
        Self { thumbnails }
    }

    pub fn render_card(
        &self,
        view: &NodeViewModel,
        tier: ZoomTier,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = &self.thumbnails;
        match tier {
            ZoomTier::ColorBlock => div()
                .w(px(120.0))
                .h(px(60.0))
                .rounded(cx.theme().radius)
                .bg(cx.theme().accent)
                .into_any_element(),
            ZoomTier::SimplifiedCard => v_flex()
                .w(px(180.0))
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .child(Label::new(view.title.clone()).text_sm())
                .into_any_element(),
            ZoomTier::Full => v_flex()
                .w(px(220.0))
                .gap_1()
                .p_3()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(Label::new(view.title.clone()).text_sm())
                        .child(Label::new(view.node_type.clone()).text_xs()),
                )
                .child(Label::new(view.summary.clone()).text_xs())
                .child(Label::new(t!("node.port.input")).text_xs())
                .into_any_element(),
        }
    }
}

fn decode_thumbnail(path: &std::path::Path, bucket: u16) -> Option<Vec<u8>> {
    let image = image::open(path).ok()?;
    let target = u32::from(bucket.max(1));
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return None;
    }
    let scale = (target as f32 / width.max(height) as f32).min(1.0);
    let resized = image.resize(
        (width as f32 * scale).max(1.0) as u32,
        (height as f32 * scale).max(1.0) as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut bytes = std::io::Cursor::new(Vec::new());
    resized.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}
