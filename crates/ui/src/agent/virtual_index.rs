use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::SharedString;

pub const DETAIL_CHUNK_BYTES: usize = 2_048;
pub const DETAIL_CHUNK_MAX_LINES: usize = 32;
pub const STREAM_SEAL_BYTES: usize = 2_048;
pub const VIEWPORT_OVERSCAN_BEFORE: usize = 16;
pub const VIEWPORT_OVERSCAN_AFTER: usize = 36;
pub const ESTIMATED_ROW_HEIGHT_PX: f32 = 84.0;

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

pub fn split_detail_chunks(source: &str, max_bytes: usize, max_lines: usize) -> Vec<Arc<str>> {
    if source.is_empty() {
        return Vec::new();
    }
    let byte_limit = max_bytes.max(256);
    let line_limit = max_lines.max(4);
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_lines = 0usize;
    let mut active_fence: Option<(&str, &str)> = None;

    for mut segment in source.split_inclusive('\n') {
        let trimmed = segment.trim();
        let closing = active_fence.is_some_and(|(_, marker)| {
            trimmed.starts_with(marker) && trimmed.bytes().all(|byte| byte == marker.as_bytes()[0])
        });
        if !closing && !current.is_empty()
            && (current.len().saturating_add(segment.len()) > byte_limit
                || current_lines >= line_limit)
            && !active_fence.is_some_and(|(header, _)| current == header)
        {
            if let Some((_, marker)) = active_fence {
                current.push_str(marker);
                current.push('\n');
            }
            chunks.push(Arc::from(current.as_str()));
            current.clear();
            current_lines = 0;
            if let Some((header, _)) = active_fence {
                current.push_str(header);
            }
        }

        if closing {
            active_fence = None;
        } else if active_fence.is_none() && segment.len() <= byte_limit / 2 {
            if let Some(marker @ ('`' | '~')) = trimmed.chars().next() {
                let length = trimmed.chars().take_while(|ch| *ch == marker).count();
                if length >= 3 {
                    active_fence = Some((segment, &trimmed[..length]));
                }
            }
        }

        while current.len() + segment.len() > byte_limit && !closing {
            let cut = segment.floor_char_boundary(byte_limit - current.len());
            current.push_str(&segment[..cut]);
            segment = &segment[cut..];
            if let Some((_, marker)) = active_fence {
                current.push('\n');
                current.push_str(marker);
                current.push('\n');
            }
            chunks.push(Arc::from(current.as_str()));
            current.clear();
            current_lines = 0;
            if let Some((header, _)) = active_fence {
                current.push_str(header);
            }
        }
        current.push_str(segment);
        current_lines += 1;
    }

    if !current.is_empty() {
        if let Some((_, marker)) = active_fence {
            if !current.ends_with('\n') {
                current.push('\n');
            }
            current.push_str(marker);
            current.push('\n');
        }
        chunks.push(Arc::from(current.as_str()));
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::{
        BlockMetrics, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES, HeightFenwickTree, split_detail_chunks,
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
    fn splits_one_long_utf8_code_line_without_repeating_oversized_headers() {
        let body = "一".repeat(8000);
        let source = format!("````json\n{body}\n````\n");
        let chunks = split_detail_chunks(&source, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES);
        assert!(chunks.iter().all(|chunk| chunk.len() <= DETAIL_CHUNK_BYTES + 16));
        let restored = chunks.iter().map(|chunk| {
            chunk.trim_start_matches("````json\n").trim_end_matches("\n````\n")
        }).collect::<String>();
        assert_eq!(restored, body);
        let long_opener = format!("```{body}");
        let chunks = split_detail_chunks(&long_opener, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES);
        assert_eq!(chunks.iter().map(|chunk| chunk.len()).sum::<usize>(), long_opener.len());
    }

    #[test]
    fn estimate_markdown_scales_with_line_count() {
        let short = BlockMetrics::estimate_markdown("hello", 640.0, 20.0, 16.0, false);
        let long = BlockMetrics::estimate_markdown(&"hello\n".repeat(20), 640.0, 20.0, 16.0, false);
        assert!(long.height_px > short.height_px * 5.0);
    }
}
