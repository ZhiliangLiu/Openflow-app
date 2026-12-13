use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::text::TextViewState;
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Pixels, SharedString, Style, TextRun, Window, WrappedLine, px, size,
};

pub const DETAIL_CHUNK_BYTES: usize = 2_048;
pub const DETAIL_CHUNK_MAX_LINES: usize = 32;
pub const STREAM_SEAL_BYTES: usize = 2_048;
pub const MAX_RESIDENT_TEXT_VIEWS: usize = 48;
pub const VIEWPORT_OVERSCAN_BEFORE: usize = 16;
pub const VIEWPORT_OVERSCAN_AFTER: usize = 36;
pub const ESTIMATED_ROW_HEIGHT_PX: f32 = 84.0;
const SHAPED_BLOCK_CACHE_CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VirtualBlockId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightSource {
    Estimated,
    Measured { width_px: u32 },
}

#[derive(Clone, Debug)]
pub struct BlockMetrics {
    pub height_px: f32,
    pub source: HeightSource,
    pub byte_len: usize,
    pub line_count: usize,
    pub is_monospace: bool,
}

impl BlockMetrics {
    pub fn estimate_markdown(
        text: &str,
        viewport_width_px: f32,
        line_height_px: f32,
        padding_y_px: f32,
        is_monospace: bool,
    ) -> Self {
        let byte_len = text.len();
        let usable_width = (viewport_width_px - 32.0).max(120.0);
        let average_character_width = if is_monospace { 7.8 } else { 8.5 };
        let characters_per_line = (usable_width / average_character_width).max(16.0);
        let mut visual_lines = 0usize;
        let mut hard_lines = 0usize;
        for line in text.split('\n') {
            hard_lines = hard_lines.saturating_add(1);
            let character_units = line.chars().fold(0.0f32, |accumulator, character| {
                if character.is_ascii() {
                    accumulator + 1.0
                } else {
                    accumulator + 1.85
                }
            });
            let wrapped = (character_units / characters_per_line).ceil().max(1.0) as usize;
            visual_lines = visual_lines.saturating_add(wrapped);
        }
        let visual_lines = visual_lines.max(1);
        let height_px = (visual_lines as f32) * line_height_px + padding_y_px;
        Self {
            height_px,
            source: HeightSource::Estimated,
            byte_len,
            line_count: hard_lines.max(1),
            is_monospace,
        }
    }

    pub fn fixed(height_px: f32) -> Self {
        Self {
            height_px: height_px.max(1.0),
            source: HeightSource::Estimated,
            byte_len: 0,
            line_count: 1,
            is_monospace: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HeightFenwickTree {
    heights: Vec<f32>,
    tree: Vec<f64>,
}

impl HeightFenwickTree {
    pub fn new() -> Self {
        Self {
            heights: Vec::new(),
            tree: vec![0.0],
        }
    }

    pub fn rebuild_from(&mut self, heights: &[f32]) {
        self.heights.clear();
        self.heights.extend_from_slice(heights);
        let count = heights.len();
        self.tree.clear();
        self.tree.resize(count + 1, 0.0);
        for index in 1..=count {
            let value = f64::from(heights[index - 1].max(0.0));
            self.tree[index] += value;
            let parent = index + (index & index.wrapping_neg());
            if parent <= count {
                self.tree[parent] += self.tree[index];
            }
        }
    }

    pub fn len(&self) -> usize {
        self.heights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    pub fn height_at(&self, index: usize) -> f32 {
        self.heights.get(index).copied().unwrap_or(0.0)
    }

    pub fn total_height(&self) -> f64 {
        self.prefix_sum(self.heights.len())
    }

    pub fn update(&mut self, index: usize, new_height: f32) -> f64 {
        let clamped = new_height.max(0.0);
        let Some(slot) = self.heights.get_mut(index) else {
            return 0.0;
        };
        let delta = f64::from(clamped) - f64::from(*slot);
        if delta.abs() < 0.01 {
            return 0.0;
        }
        *slot = clamped;
        let mut cursor = index + 1;
        let count = self.heights.len();
        while cursor <= count {
            self.tree[cursor] += delta;
            cursor += cursor & cursor.wrapping_neg();
        }
        delta
    }

    pub fn prefix_sum(&self, count: usize) -> f64 {
        let mut cursor = count.min(self.heights.len());
        let mut sum = 0.0;
        while cursor > 0 {
            sum += self.tree[cursor];
            cursor -= cursor & cursor.wrapping_neg();
        }
        sum
    }

    pub fn find_index_at_y(&self, target_y: f64) -> (usize, f64) {
        let count = self.heights.len();
        if count == 0 || target_y <= 0.0 {
            return (0, 0.0);
        }
        let mut index = 0usize;
        let mut accumulated = 0.0f64;
        let mut bit = 1usize << (usize::BITS - 1 - count.leading_zeros());
        while bit > 0 {
            let next = index + bit;
            if next <= count && accumulated + self.tree[next] <= target_y {
                accumulated += self.tree[next];
                index = next;
            }
            bit >>= 1;
        }
        if index >= count {
            let last = count - 1;
            return (last, self.prefix_sum(last));
        }
        (index, accumulated)
    }

    pub fn visible_range(
        &self,
        scroll_top: f64,
        viewport_height: f64,
        overscan_px: f64,
    ) -> Range<usize> {
        if self.heights.is_empty() {
            return 0..0;
        }
        let start_y = (scroll_top - overscan_px).max(0.0);
        let end_y = (scroll_top + viewport_height + overscan_px).max(0.0);
        let (start_index, _) = self.find_index_at_y(start_y);
        let (end_index, _) = self.find_index_at_y(end_y);
        start_index..(end_index + 1).min(self.heights.len())
    }

    pub fn anchor_scroll_compensation(
        &self,
        anchor_index: usize,
        updated_index: usize,
        height_delta: f64,
    ) -> f64 {
        if updated_index < anchor_index {
            height_delta
        } else {
            0.0
        }
    }
}

#[derive(Default)]
pub struct TranscriptIndex {
    pub tool_index: HashMap<SharedString, usize>,
    pub thinking_index: HashMap<SharedString, usize>,
    pub user_index: HashMap<SharedString, usize>,
    pub assistant_turn_tail: HashMap<SharedString, usize>,
    pub last_assistant_chunk: Option<usize>,
    pub image_user_indices: Vec<usize>,
    pub thinking_detail_counts: HashMap<SharedString, usize>,
    pub tool_detail_counts: HashMap<SharedString, usize>,
}

impl TranscriptIndex {
    pub fn clear(&mut self) {
        self.tool_index.clear();
        self.thinking_index.clear();
        self.user_index.clear();
        self.assistant_turn_tail.clear();
        self.last_assistant_chunk = None;
        self.image_user_indices.clear();
        self.thinking_detail_counts.clear();
        self.tool_detail_counts.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PooledRowKey {
    AssistantChunk(u64),
    ThinkingDetail(u64),
    ToolDetail(u64),
}

struct PooledSlot {
    bound_key: Option<PooledRowKey>,
    last_used_tick: u64,
    entity: Entity<TextViewState>,
}

pub struct TextViewSlotPool {
    capacity: usize,
    tick: u64,
    slots: Vec<PooledSlot>,
    key_to_slot: HashMap<PooledRowKey, usize>,
}

impl TextViewSlotPool {
    pub fn new(capacity: usize) -> Self {
        let limit = capacity.max(8);
        Self {
            capacity: limit,
            tick: 0,
            slots: Vec::with_capacity(limit),
            key_to_slot: HashMap::with_capacity(limit),
        }
    }

    pub fn begin_sync(&mut self) {
        self.tick = self.tick.wrapping_add(1);
    }

    pub fn resident_count(&self) -> usize {
        self.key_to_slot.len()
    }

    pub fn total_slots(&self) -> usize {
        self.slots.len()
    }

    pub fn release(&mut self, key: PooledRowKey) {
        if let Some(slot_index) = self.key_to_slot.remove(&key)
            && let Some(slot) = self.slots.get_mut(slot_index)
        {
            slot.bound_key = None;
        }
    }

    pub fn clear_bindings(&mut self) {
        self.key_to_slot.clear();
        for slot in &mut self.slots {
            slot.bound_key = None;
        }
    }

    pub fn acquire_or_rebind<FCreate, FRebind>(
        &mut self,
        key: PooledRowKey,
        protected: &HashSet<PooledRowKey>,
        create: FCreate,
        rebind: FRebind,
    ) -> (Entity<TextViewState>, Option<PooledRowKey>)
    where
        FCreate: FnOnce() -> Entity<TextViewState>,
        FRebind: FnOnce(&Entity<TextViewState>),
    {
        if let Some(&slot_index) = self.key_to_slot.get(&key) {
            let slot = &mut self.slots[slot_index];
            slot.last_used_tick = self.tick;
            return (slot.entity.clone(), None);
        }

        if let Some((slot_index, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, slot)| slot.bound_key.is_none())
        {
            rebind(&slot.entity);
            slot.bound_key = Some(key);
            slot.last_used_tick = self.tick;
            self.key_to_slot.insert(key, slot_index);
            return (slot.entity.clone(), None);
        }

        if self.slots.len() < self.capacity {
            let slot_index = self.slots.len();
            let entity = create();
            self.slots.push(PooledSlot {
                bound_key: Some(key),
                last_used_tick: self.tick,
                entity: entity.clone(),
            });
            self.key_to_slot.insert(key, slot_index);
            return (entity, None);
        }

        let mut victim_index = None;
        let mut oldest_tick = u64::MAX;
        for (index, slot) in self.slots.iter().enumerate() {
            let is_protected = slot
                .bound_key
                .is_some_and(|bound| protected.contains(&bound));
            if !is_protected && slot.last_used_tick < oldest_tick {
                oldest_tick = slot.last_used_tick;
                victim_index = Some(index);
            }
        }

        let Some(chosen_index) = victim_index else {
            let slot_index = self.slots.len();
            let entity = create();
            self.slots.push(PooledSlot {
                bound_key: Some(key),
                last_used_tick: self.tick,
                entity: entity.clone(),
            });
            self.key_to_slot.insert(key, slot_index);
            return (entity, None);
        };

        let evicted = self.slots[chosen_index].bound_key.take();
        if let Some(evicted_key) = evicted {
            self.key_to_slot.remove(&evicted_key);
        }
        let slot = &mut self.slots[chosen_index];
        rebind(&slot.entity);
        slot.bound_key = Some(key);
        slot.last_used_tick = self.tick;
        self.key_to_slot.insert(key, chosen_index);
        (slot.entity.clone(), evicted)
    }
}

pub fn split_detail_chunks(source: &str, max_bytes: usize, max_lines: usize) -> Vec<Arc<str>> {
    if source.is_empty() {
        return Vec::new();
    }
    let byte_limit = max_bytes.max(256);
    let line_limit = max_lines.max(4);
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_lines = 0usize;
    let mut active_fence: Option<String> = None;

    for segment in source.split_inclusive('\n') {
        let trimmed = segment.trim_start();
        let fence_marker = parse_fence_opener(trimmed);
        let exceeds_limits = !current.is_empty()
            && (current.len().saturating_add(segment.len()) > byte_limit
                || current_lines >= line_limit);
        if exceeds_limits {
            if active_fence.is_some() {
                if !current.ends_with('\n') {
                    current.push('\n');
                }
                current.push_str("```\n");
            }
            chunks.push(Arc::from(current.as_str()));
            current.clear();
            current_lines = 0;
            if let Some(fence_header) = active_fence.as_ref() {
                current.push_str(fence_header);
                current.push('\n');
            }
        }

        if let Some(opener) = fence_marker {
            if active_fence.is_none() {
                active_fence = Some(opener);
            } else if trimmed.starts_with("```") && trimmed.trim_matches('`').trim().is_empty() {
                active_fence = None;
            }
        }

        if segment.len() > byte_limit && current.is_empty() {
            let mut slice_start = 0usize;
            while slice_start < segment.len() {
                let mut slice_end = (slice_start + byte_limit).min(segment.len());
                while slice_end > slice_start && !segment.is_char_boundary(slice_end) {
                    slice_end -= 1;
                }
                if slice_end == slice_start {
                    break;
                }
                let piece = &segment[slice_start..slice_end];
                if let Some(fence_header) = active_fence.as_ref() {
                    let mut wrapped = String::with_capacity(fence_header.len() + piece.len() + 8);
                    wrapped.push_str(fence_header);
                    wrapped.push('\n');
                    wrapped.push_str(piece);
                    if !piece.ends_with('\n') {
                        wrapped.push('\n');
                    }
                    wrapped.push_str("```\n");
                    chunks.push(Arc::from(wrapped.as_str()));
                } else {
                    chunks.push(Arc::from(piece));
                }
                slice_start = slice_end;
            }
            continue;
        }

        current.push_str(segment);
        current_lines = current_lines.saturating_add(1);
    }

    if !current.is_empty() {
        if active_fence.is_some() {
            if !current.ends_with('\n') {
                current.push('\n');
            }
            current.push_str("```\n");
        }
        chunks.push(Arc::from(current.as_str()));
    }

    chunks
}

fn parse_fence_opener(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with("```") {
        return None;
    }
    let line = trimmed.trim_end_matches(['\r', '\n']);
    Some(line.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ShapedBlockKey {
    content_hash: u64,
    width_bucket_px: u32,
    font_size_bits: u32,
    line_height_bits: u32,
    color_bits: u64,
}

#[derive(Clone)]
struct CachedShapedBlock {
    lines: Arc<Vec<Arc<WrappedLine>>>,
    total_height: Pixels,
    last_used_tick: u64,
}

struct ShapedBlockCache {
    tick: u64,
    capacity: usize,
    entries: HashMap<ShapedBlockKey, CachedShapedBlock>,
}

impl ShapedBlockCache {
    fn new(capacity: usize) -> Self {
        Self {
            tick: 0,
            capacity: capacity.max(32),
            entries: HashMap::with_capacity(capacity.max(32)),
        }
    }

    fn get(&mut self, key: ShapedBlockKey) -> Option<(Arc<Vec<Arc<WrappedLine>>>, Pixels)> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used_tick = tick;
        Some((entry.lines.clone(), entry.total_height))
    }

    fn insert(
        &mut self,
        key: ShapedBlockKey,
        lines: Arc<Vec<Arc<WrappedLine>>>,
        total_height: Pixels,
    ) {
        self.tick = self.tick.wrapping_add(1);
        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_tick)
                .map(|(entry_key, _)| *entry_key);
            if let Some(victim_key) = victim {
                self.entries.remove(&victim_key);
            }
        }
        self.entries.insert(
            key,
            CachedShapedBlock {
                lines,
                total_height,
                last_used_tick: self.tick,
            },
        );
    }
}

thread_local! {
    static SHAPED_BLOCK_CACHE: RefCell<ShapedBlockCache> =
        RefCell::new(ShapedBlockCache::new(SHAPED_BLOCK_CACHE_CAPACITY));
}

fn hash_content(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn hash_color(color: Hsla) -> u64 {
    let mut hasher = DefaultHasher::new();
    color.h.to_bits().hash(&mut hasher);
    color.s.to_bits().hash(&mut hasher);
    color.l.to_bits().hash(&mut hasher);
    color.a.to_bits().hash(&mut hasher);
    hasher.finish()
}

pub struct StaticBlockText {
    id: ElementId,
    text: Arc<str>,
    color: Hsla,
}

impl StaticBlockText {
    pub fn new(id: ElementId, text: Arc<str>, color: Hsla) -> Self {
        Self { id, text, color }
    }
}

pub struct StaticBlockLayoutState {
    lines: Rc<RefCell<Arc<Vec<Arc<WrappedLine>>>>>,
    line_height: Pixels,
}

impl IntoElement for StaticBlockText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for StaticBlockText {
    type RequestLayoutState = StaticBlockLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text_style = window.text_style();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = text_style.line_height_in_pixels(window.rem_size());
        let color = self.color;
        let text = self.text.clone();
        let font = text_style.font();
        let content_hash = hash_content(&text);
        let color_bits = hash_color(color);
        let font_size_bits = f32::from(font_size).to_bits();
        let line_height_bits = f32::from(line_height).to_bits();

        let shared_lines: Rc<RefCell<Arc<Vec<Arc<WrappedLine>>>>> =
            Rc::new(RefCell::new(Arc::new(Vec::new())));
        let layout_id = window.request_measured_layout(Style::default(), {
            let text = text.clone();
            let shared_lines = shared_lines.clone();
            move |known_dimensions, available_space, window, _cx| {
                let wrap_width = known_dimensions
                    .width
                    .or(match available_space.width {
                        gpui_kit::AvailableSpace::Definite(width) => Some(width),
                        gpui_kit::AvailableSpace::MinContent
                        | gpui_kit::AvailableSpace::MaxContent => None,
                    })
                    .unwrap_or_else(|| px(640.0))
                    .max(px(80.0));
                let width_bucket_px = (f32::from(wrap_width).round() as u32).max(1);
                let cache_key = ShapedBlockKey {
                    content_hash,
                    width_bucket_px,
                    font_size_bits,
                    line_height_bits,
                    color_bits,
                };
                if let Some((cached_lines, cached_height)) =
                    SHAPED_BLOCK_CACHE.with(|cache| cache.borrow_mut().get(cache_key))
                {
                    *shared_lines.borrow_mut() = cached_lines;
                    return size(wrap_width, cached_height);
                }

                let mut shaped = Vec::new();
                let mut total_height = Pixels::ZERO;
                let text_system = window.text_system();
                for paragraph in text.split('\n') {
                    let line_text: SharedString = if paragraph.is_empty() {
                        SharedString::from(" ")
                    } else {
                        SharedString::from(paragraph.to_owned())
                    };
                    let run = TextRun {
                        len: line_text.len(),
                        font: font.clone(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    if let Ok(wrapped) =
                        text_system.shape_text(line_text, font_size, &[run], Some(wrap_width), None)
                    {
                        for wrapped_line in wrapped {
                            let line_rows = wrapped_line.wrap_boundaries.len().saturating_add(1);
                            total_height += line_height * (line_rows as f32);
                            shaped.push(Arc::new(wrapped_line));
                        }
                    } else {
                        total_height += line_height;
                    }
                }
                let final_height = total_height.max(line_height);
                let lines_arc = Arc::new(shaped);
                SHAPED_BLOCK_CACHE.with(|cache| {
                    cache
                        .borrow_mut()
                        .insert(cache_key, lines_arc.clone(), final_height);
                });
                *shared_lines.borrow_mut() = lines_arc;
                size(wrap_width, final_height)
            }
        });
        (
            layout_id,
            StaticBlockLayoutState {
                lines: shared_lines,
                line_height,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut cursor_y = bounds.origin.y;
        let line_height = request_layout.line_height;
        let lines = request_layout.lines.borrow().clone();
        for wrapped_line in lines.iter() {
            let line_rows = wrapped_line.wrap_boundaries.len().saturating_add(1);
            let origin = gpui_kit::point(bounds.origin.x, cursor_y);
            if let Err(error) = wrapped_line.paint(
                origin,
                line_height,
                gpui_kit::TextAlign::Left,
                Some(bounds),
                window,
                cx,
            ) {
                logging::trace!(reason = ?error, "static block text paint skipped");
            }
            cursor_y += line_height * (line_rows as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::base::text::TextViewState;
    use gpui_kit::{AppContext, TestAppContext};

    use super::{
        BlockMetrics, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES, HeightFenwickTree, PooledRowKey,
        TextViewSlotPool, split_detail_chunks,
    };

    #[test]
    fn fenwick_tree_handles_fifty_thousand_blocks_accurately() {
        let mut tree = HeightFenwickTree::new();
        let heights: Vec<f32> = (0..50_000)
            .map(|index| 40.0 + (index % 7) as f32 * 10.0)
            .collect();
        tree.rebuild_from(&heights);
        assert_eq!(tree.len(), 50_000);
        let expected_total: f64 = heights.iter().map(|height| f64::from(*height)).sum();
        assert!((tree.total_height() - expected_total).abs() < 1e-3);

        let delta = tree.update(12_345, 240.0);
        assert!((delta - (240.0 - f64::from(heights[12_345]))).abs() < 1e-3);
        assert!((tree.total_height() - (expected_total + delta)).abs() < 1e-3);

        let y_of_20000 = tree.prefix_sum(20_000);
        let (found_index, found_y) = tree.find_index_at_y(y_of_20000 + 5.0);
        assert_eq!(found_index, 20_000);
        assert!((found_y - y_of_20000).abs() < 1e-3);

        let range = tree.visible_range(y_of_20000, 800.0, 200.0);
        assert!(range.start <= 20_000);
        assert!(range.end > 20_000);
        assert!(range.len() < 40);
    }

    #[test]
    fn split_detail_chunks_bounds_half_megabyte_fenced_output() {
        let mut source = String::from("```rust\n");
        for index in 0..15_000 {
            source.push_str(&format!("let line_{index} = {index};\n"));
        }
        source.push_str("```\n");
        let chunks = split_detail_chunks(&source, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES);
        assert!(chunks.len() > 100);
        for chunk in &chunks {
            assert!(chunk.len() <= DETAIL_CHUNK_BYTES + 128);
            assert_eq!(chunk.matches("```").count() % 2, 0);
        }
    }

    #[test]
    fn estimate_markdown_scales_with_line_count() {
        let short = BlockMetrics::estimate_markdown("hello", 640.0, 20.0, 16.0, false);
        let long = BlockMetrics::estimate_markdown(&"hello\n".repeat(20), 640.0, 20.0, 16.0, false);
        assert!(long.height_px > short.height_px * 5.0);
    }

    #[gpui_kit::test]
    fn slot_pool_caps_resident_entities_and_reuses_slots(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut pool = TextViewSlotPool::new(8);
            let mut protected = HashSet::new();
            for index in 0..32u64 {
                pool.begin_sync();
                let key = PooledRowKey::AssistantChunk(index);
                protected.clear();
                protected.insert(key);
                let _ = pool.acquire_or_rebind(
                    key,
                    &protected,
                    || cx.new(|cx| TextViewState::markdown("initial", cx)),
                    |entity| {
                        entity.update(cx, |state, cx| state.set_text("rebound", cx));
                    },
                );
            }
            assert_eq!(pool.total_slots(), 8);
            assert_eq!(pool.resident_count(), 8);
        });
    }
}
