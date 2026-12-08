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
}

impl ThumbnailCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1),
            bytes_used: 0,
            entries: HashMap::new(),
            order: Vec::new(),
            visible: HashSet::new(),
        }
    }

    pub fn request(
        &mut self,
        key: ThumbnailKey,
        _source_path: std::path::PathBuf,
        in_viewport: bool,
        _cx: &mut Context<Self>,
    ) -> Option<Arc<Image>> {
        if in_viewport {
            self.visible.insert(key.clone());
        }
        if let Some((image, _)) = self.entries.get(&key) {
            return Some(Arc::clone(image));
        }
        let image = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            PLACEHOLDER_PNG.to_vec(),
        ));
        let cost = cost_for(&key);
        self.entries.insert(key.clone(), (Arc::clone(&image), cost));
        self.order.push(key);
        self.bytes_used = self.bytes_used.saturating_add(cost);
        self.evict();
        Some(image)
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

fn cost_for(key: &ThumbnailKey) -> usize {
    let bucket = usize::from(key.bucket_px.max(1));
    bucket * bucket * 4
}

const PLACEHOLDER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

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
