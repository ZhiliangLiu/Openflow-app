use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ClipboardItem, Element, ElementId, Font, FontStyle,
    FontWeight, GlobalElementId, Hsla, InspectorElementId, InteractiveElement as _, IntoElement,
    LayoutId, ParentElement as _, Pixels, SharedString, StrikethroughStyle, Style, Styled as _,
    TextAlign, TextRun, UnderlineStyle, Window, WrappedLine, div, font, point, px, size,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icon_button::IconButton;
use crate::design::icons::{Concept, concept};
use crate::design::{scaled, typography};

const PARSED_MARKDOWN_CACHE_CAPACITY: usize = 512;
const SHAPED_STYLED_CACHE_CAPACITY: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    pub text: SharedString,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strikethrough: bool,
    pub link_url: Option<SharedString>,
}

impl InlineSpan {
    fn plain(text: String) -> Self {
        Self {
            text: SharedString::from(text),
            bold: false,
            italic: false,
            code: false,
            strikethrough: false,
            link_url: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
    },
    Paragraph {
        spans: Vec<InlineSpan>,
    },
    BulletItem {
        indent: u8,
        spans: Vec<InlineSpan>,
    },
    OrderedItem {
        indent: u8,
        number: SharedString,
        spans: Vec<InlineSpan>,
    },
    Blockquote {
        spans: Vec<InlineSpan>,
    },
    CodeBlock {
        lang: Option<SharedString>,
        code: SharedString,
    },
    HorizontalRule,
    Table {
        headers: Vec<Vec<InlineSpan>>,
        rows: Vec<Vec<Vec<InlineSpan>>>,
    },
}

#[derive(Clone)]
struct CachedParsedMarkdown {
    source: Arc<str>,
    blocks: Arc<Vec<MarkdownBlock>>,
    last_used_tick: u64,
}

struct ParsedMarkdownCache {
    tick: u64,
    capacity: usize,
    entries: HashMap<(u64, usize), CachedParsedMarkdown>,
}

impl ParsedMarkdownCache {
    fn new(capacity: usize) -> Self {
        let limit = capacity.max(32);
        Self {
            tick: 0,
            capacity: limit,
            entries: HashMap::with_capacity(limit),
        }
    }

    fn get_or_parse(&mut self, source: &Arc<str>) -> Arc<Vec<MarkdownBlock>> {
        self.tick = self.tick.wrapping_add(1);
        let key = (hash_str(source), source.len());
        if let Some(entry) = self.entries.get_mut(&key)
            && (Arc::ptr_eq(&entry.source, source) || entry.source.as_ref() == source.as_ref())
        {
            entry.last_used_tick = self.tick;
            return entry.blocks.clone();
        }

        let blocks = Arc::new(parse_markdown_blocks(source));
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
            CachedParsedMarkdown {
                source: source.clone(),
                blocks: blocks.clone(),
                last_used_tick: self.tick,
            },
        );
        blocks
    }
}

thread_local! {
    static PARSED_MARKDOWN_CACHE: RefCell<ParsedMarkdownCache> =
        RefCell::new(ParsedMarkdownCache::new(PARSED_MARKDOWN_CACHE_CAPACITY));
}

pub fn parse_markdown_blocks_cached(source: &Arc<str>) -> Arc<Vec<MarkdownBlock>> {
    PARSED_MARKDOWN_CACHE.with(|cache| cache.borrow_mut().get_or_parse(source))
}

pub fn parse_markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut index = 0usize;

    while index < lines.len() {
        let raw_line = lines[index];
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }

        if let Some(fence_lang) = parse_fence_start(trimmed) {
            index += 1;
            let mut code_lines = Vec::new();
            while index < lines.len() {
                let candidate = lines[index];
                if is_fence_end(candidate.trim()) {
                    index += 1;
                    break;
                }
                code_lines.push(candidate);
                index += 1;
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang: fence_lang.map(SharedString::from),
                code: SharedString::from(code_lines.join("\n")),
            });
            continue;
        }

        if is_horizontal_rule(trimmed) {
            blocks.push(MarkdownBlock::HorizontalRule);
            index += 1;
            continue;
        }

        if let Some((level, content)) = parse_heading(trimmed) {
            blocks.push(MarkdownBlock::Heading {
                level,
                spans: parse_inline_spans(content),
            });
            index += 1;
            continue;
        }

        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while index < lines.len() {
                let candidate = lines[index].trim();
                let Some(rest) = candidate.strip_prefix('>') else {
                    break;
                };
                quote_lines.push(rest.trim_start());
                index += 1;
            }
            blocks.push(MarkdownBlock::Blockquote {
                spans: parse_inline_spans(&quote_lines.join("\n")),
            });
            continue;
        }

        if index + 1 < lines.len()
            && looks_like_table_row(trimmed)
            && is_table_separator(lines[index + 1].trim())
        {
            let headers = split_table_cells(trimmed)
                .into_iter()
                .map(|cell| parse_inline_spans(&cell))
                .collect();
            index += 2;
            let mut rows = Vec::new();
            while index < lines.len() && looks_like_table_row(lines[index].trim()) {
                let row = split_table_cells(lines[index].trim())
                    .into_iter()
                    .map(|cell| parse_inline_spans(&cell))
                    .collect();
                rows.push(row);
                index += 1;
            }
            blocks.push(MarkdownBlock::Table { headers, rows });
            continue;
        }

        if let Some((indent, content)) = parse_bullet_item(raw_line) {
            blocks.push(MarkdownBlock::BulletItem {
                indent,
                spans: parse_inline_spans(content),
            });
            index += 1;
            continue;
        }

        if let Some((indent, number, content)) = parse_ordered_item(raw_line) {
            blocks.push(MarkdownBlock::OrderedItem {
                indent,
                number: SharedString::from(number),
                spans: parse_inline_spans(content),
            });
            index += 1;
            continue;
        }

        let mut paragraph_lines = Vec::new();
        while index < lines.len() {
            let candidate = lines[index];
            let candidate_trimmed = candidate.trim();
            if candidate_trimmed.is_empty()
                || parse_fence_start(candidate_trimmed).is_some()
                || is_horizontal_rule(candidate_trimmed)
                || parse_heading(candidate_trimmed).is_some()
                || candidate_trimmed.starts_with('>')
                || parse_bullet_item(candidate).is_some()
                || parse_ordered_item(candidate).is_some()
                || (index + 1 < lines.len()
                    && looks_like_table_row(candidate_trimmed)
                    && is_table_separator(lines[index + 1].trim()))
            {
                break;
            }
            paragraph_lines.push(candidate);
            index += 1;
        }
        if !paragraph_lines.is_empty() {
            blocks.push(MarkdownBlock::Paragraph {
                spans: parse_inline_spans(&paragraph_lines.join("\n")),
            });
        }
    }

    blocks
}

fn parse_fence_start(trimmed: &str) -> Option<Option<String>> {
    if !trimmed.starts_with("```") {
        return None;
    }
    let rest = trimmed.trim_start_matches('`').trim();
    if rest.is_empty() {
        Some(None)
    } else {
        let lang = rest.split_whitespace().next().unwrap_or(rest);
        Some(Some(lang.to_owned()))
    }
}

fn is_fence_end(trimmed: &str) -> bool {
    trimmed.starts_with("```") && trimmed.trim_matches('`').trim().is_empty()
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let non_space: Vec<char> = trimmed.chars().filter(|ch| !ch.is_whitespace()).collect();
    if non_space.len() < 3 {
        return false;
    }
    let first = non_space[0];
    matches!(first, '-' | '*' | '_') && non_space.iter().all(|&ch| ch == first)
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&byte| byte == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    let content = rest.strip_prefix(' ')?;
    Some((hashes as u8, content.trim_end_matches('#').trim()))
}

fn parse_bullet_item(line: &str) -> Option<(u8, &str)> {
    let leading_spaces = line.bytes().take_while(|&byte| byte == b' ').count();
    let trimmed = line.get(leading_spaces..)?;
    let rest = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))?;
    let indent = (leading_spaces / 2).min(4) as u8;
    Some((indent, rest))
}

fn parse_ordered_item(line: &str) -> Option<(u8, String, &str)> {
    let leading_spaces = line.bytes().take_while(|&byte| byte == b' ').count();
    let trimmed = line.get(leading_spaces..)?;
    let digits = trimmed
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 || digits > 6 {
        return None;
    }
    let after_digits = trimmed.get(digits..)?;
    let rest = after_digits
        .strip_prefix(". ")
        .or_else(|| after_digits.strip_prefix(") "))?;
    let number = trimmed.get(..digits)?.to_owned();
    let indent = (leading_spaces / 2).min(4) as u8;
    Some((indent, number, rest))
}

fn looks_like_table_row(trimmed: &str) -> bool {
    trimmed.contains('|') && trimmed.len() >= 3
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return false;
    }
    trimmed
        .chars()
        .all(|ch| matches!(ch, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_table_cells(trimmed: &str) -> Vec<String> {
    let stripped = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed.strip_prefix('|').unwrap_or(trimmed));
    stripped
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

pub fn parse_inline_spans(input: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let bytes = input.as_bytes();
    let mut index = 0usize;

    while index < bytes.len() {
        let rest = &input[index..];

        if rest.starts_with('`')
            && let Some(end_offset) = rest[1..].find('`')
            && end_offset > 0
        {
            flush_plain(&mut plain, &mut spans);
            let code_text = &rest[1..1 + end_offset];
            spans.push(InlineSpan {
                text: SharedString::from(code_text.to_owned()),
                bold: false,
                italic: false,
                code: true,
                strikethrough: false,
                link_url: None,
            });
            index += end_offset + 2;
            continue;
        }

        if (rest.starts_with("**") || rest.starts_with("__"))
            && let Some(delimiter) = rest.get(..2)
            && let Some(end_offset) = rest[2..].find(delimiter)
            && end_offset > 0
        {
            flush_plain(&mut plain, &mut spans);
            let inner = &rest[2..2 + end_offset];
            spans.push(InlineSpan {
                text: SharedString::from(inner.to_owned()),
                bold: true,
                italic: false,
                code: false,
                strikethrough: false,
                link_url: None,
            });
            index += end_offset + 4;
            continue;
        }

        if rest.starts_with("~~")
            && let Some(end_offset) = rest[2..].find("~~")
            && end_offset > 0
        {
            flush_plain(&mut plain, &mut spans);
            let inner = &rest[2..2 + end_offset];
            spans.push(InlineSpan {
                text: SharedString::from(inner.to_owned()),
                bold: false,
                italic: false,
                code: false,
                strikethrough: true,
                link_url: None,
            });
            index += end_offset + 4;
            continue;
        }

        if rest.starts_with('*')
            && !rest.starts_with("**")
            && let Some(end_offset) = rest[1..].find('*')
            && end_offset > 0
        {
            flush_plain(&mut plain, &mut spans);
            let inner = &rest[1..1 + end_offset];
            spans.push(InlineSpan {
                text: SharedString::from(inner.to_owned()),
                bold: false,
                italic: true,
                code: false,
                strikethrough: false,
                link_url: None,
            });
            index += end_offset + 2;
            continue;
        }

        if rest.starts_with('[')
            && let Some(close_bracket) = rest[1..].find("](")
            && let Some(close_paren) = rest[1 + close_bracket + 2..].find(')')
        {
            let label = &rest[1..1 + close_bracket];
            let url = &rest[1 + close_bracket + 2..1 + close_bracket + 2 + close_paren];
            if !label.is_empty() && !url.is_empty() {
                flush_plain(&mut plain, &mut spans);
                spans.push(InlineSpan {
                    text: SharedString::from(label.to_owned()),
                    bold: false,
                    italic: false,
                    code: false,
                    strikethrough: false,
                    link_url: Some(SharedString::from(url.to_owned())),
                });
                index += 1 + close_bracket + 2 + close_paren + 1;
                continue;
            }
        }

        if let Some(character) = rest.chars().next() {
            plain.push(character);
            index += character.len_utf8();
        } else {
            break;
        }
    }

    flush_plain(&mut plain, &mut spans);
    if spans.is_empty() {
        spans.push(InlineSpan::plain(String::new()));
    }
    spans
}

fn flush_plain(plain: &mut String, spans: &mut Vec<InlineSpan>) {
    if !plain.is_empty() {
        let taken = std::mem::take(plain);
        spans.push(InlineSpan::plain(taken));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StyledBlockKey {
    text_hash: u64,
    text_len: usize,
    runs_hash: u64,
    width_bucket_px: u32,
    font_size_bits: u32,
    line_height_bits: u32,
}

#[derive(Clone)]
struct CachedStyledLines {
    lines: Arc<Vec<Arc<WrappedLine>>>,
    total_height: Pixels,
    last_used_tick: u64,
}

struct ShapedStyledCache {
    tick: u64,
    capacity: usize,
    entries: HashMap<StyledBlockKey, CachedStyledLines>,
}

impl ShapedStyledCache {
    fn new(capacity: usize) -> Self {
        let limit = capacity.max(32);
        Self {
            tick: 0,
            capacity: limit,
            entries: HashMap::with_capacity(limit),
        }
    }

    fn get(&mut self, key: StyledBlockKey) -> Option<(Arc<Vec<Arc<WrappedLine>>>, Pixels)> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used_tick = tick;
        Some((entry.lines.clone(), entry.total_height))
    }

    fn insert(
        &mut self,
        key: StyledBlockKey,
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
            CachedStyledLines {
                lines,
                total_height,
                last_used_tick: self.tick,
            },
        );
    }
}

thread_local! {
    static SHAPED_STYLED_CACHE: RefCell<ShapedStyledCache> =
        RefCell::new(ShapedStyledCache::new(SHAPED_STYLED_CACHE_CAPACITY));
}

fn hash_str(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn hash_color(color: Hsla, hasher: &mut DefaultHasher) {
    color.h.to_bits().hash(hasher);
    color.s.to_bits().hash(hasher);
    color.l.to_bits().hash(hasher);
    color.a.to_bits().hash(hasher);
}

fn hash_runs(runs: &[TextRun]) -> u64 {
    let mut hasher = DefaultHasher::new();
    runs.len().hash(&mut hasher);
    for run in runs {
        run.len.hash(&mut hasher);
        run.font.family.hash(&mut hasher);
        run.font.weight.0.to_bits().hash(&mut hasher);
        (run.font.style as u8).hash(&mut hasher);
        hash_color(run.color, &mut hasher);
        run.background_color.is_some().hash(&mut hasher);
        if let Some(background) = run.background_color {
            hash_color(background, &mut hasher);
        }
        run.underline.is_some().hash(&mut hasher);
        run.strikethrough.is_some().hash(&mut hasher);
    }
    hasher.finish()
}

fn slice_runs_for_range(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    let mut sliced = Vec::new();
    let mut offset = 0usize;
    for run in runs {
        let run_end = offset.saturating_add(run.len);
        let overlap_start = offset.max(start);
        let overlap_end = run_end.min(end);
        if overlap_end > overlap_start {
            let mut piece = run.clone();
            piece.len = overlap_end - overlap_start;
            sliced.push(piece);
        }
        offset = run_end;
        if offset >= end {
            break;
        }
    }
    sliced
}

pub struct CachedStyledText {
    id: ElementId,
    text: SharedString,
    runs: Arc<Vec<TextRun>>,
    runs_hash: u64,
    font_size: Pixels,
    line_height: Pixels,
}

impl CachedStyledText {
    pub fn new(
        id: ElementId,
        text: SharedString,
        runs: Vec<TextRun>,
        font_size: Pixels,
        line_height: Pixels,
    ) -> Self {
        let runs_hash = hash_runs(&runs);
        Self {
            id,
            text,
            runs: Arc::new(runs),
            runs_hash,
            font_size,
            line_height,
        }
    }
}

pub struct CachedStyledLayoutState {
    lines: Rc<RefCell<Arc<Vec<Arc<WrappedLine>>>>>,
    line_height: Pixels,
}

impl IntoElement for CachedStyledText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CachedStyledText {
    type RequestLayoutState = CachedStyledLayoutState;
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
        let font_size = self.font_size;
        let line_height = self.line_height;
        let text = self.text.clone();
        let runs = self.runs.clone();
        let text_hash = hash_str(&text);
        let text_len = text.len();
        let runs_hash = self.runs_hash;
        let font_size_bits = f32::from(font_size).to_bits();
        let line_height_bits = f32::from(line_height).to_bits();

        let shared_lines: Rc<RefCell<Arc<Vec<Arc<WrappedLine>>>>> =
            Rc::new(RefCell::new(Arc::new(Vec::new())));
        let layout_id = window.request_measured_layout(Style::default(), {
            let shared_lines = shared_lines.clone();
            move |known_dimensions, available_space, window, _cx| {
                let wrap_width = known_dimensions
                    .width
                    .or(match available_space.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    })
                    .unwrap_or_else(|| px(640.0))
                    .max(px(80.0));
                let width_bucket_px = (f32::from(wrap_width).round() as u32).max(1);
                let cache_key = StyledBlockKey {
                    text_hash,
                    text_len,
                    runs_hash,
                    width_bucket_px,
                    font_size_bits,
                    line_height_bits,
                };
                if let Some((cached_lines, cached_height)) =
                    SHAPED_STYLED_CACHE.with(|cache| cache.borrow_mut().get(cache_key))
                {
                    *shared_lines.borrow_mut() = cached_lines;
                    return size(wrap_width, cached_height);
                }

                let mut shaped = Vec::new();
                let mut total_height = Pixels::ZERO;
                let text_system = window.text_system();
                let fallback_run = runs.first().cloned().unwrap_or_default();
                let mut byte_offset = 0usize;
                for segment in text.split('\n') {
                    let seg_len = segment.len();
                    let seg_end = byte_offset.saturating_add(seg_len);
                    let (line_text, line_runs) = if seg_len == 0 {
                        let mut blank_run = fallback_run.clone();
                        blank_run.len = 1;
                        (SharedString::from(" "), vec![blank_run])
                    } else {
                        let sliced = slice_runs_for_range(&runs, byte_offset, seg_end);
                        let checked_runs = if sliced.is_empty() {
                            let mut single = fallback_run.clone();
                            single.len = seg_len;
                            vec![single]
                        } else {
                            sliced
                        };
                        (SharedString::from(segment.to_owned()), checked_runs)
                    };
                    if let Ok(wrapped) = text_system.shape_text(
                        line_text,
                        font_size,
                        &line_runs,
                        Some(wrap_width),
                        None,
                    ) {
                        for wrapped_line in wrapped {
                            let line_rows = wrapped_line.wrap_boundaries.len().saturating_add(1);
                            total_height += line_height * (line_rows as f32);
                            shaped.push(Arc::new(wrapped_line));
                        }
                    } else {
                        total_height += line_height;
                    }
                    byte_offset = seg_end.saturating_add(1);
                }
                let final_height = total_height.max(line_height);
                let lines_arc = Arc::new(shaped);
                SHAPED_STYLED_CACHE.with(|cache| {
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
            CachedStyledLayoutState {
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
            let origin = point(bounds.origin.x, cursor_y);
            if let Err(error) = wrapped_line.paint(
                origin,
                line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            ) {
                logging::trace!(reason = ?error, "cached styled text paint skipped");
            }
            cursor_y += line_height * (line_rows as f32);
        }
    }
}

fn build_spans_runs(
    spans: &[InlineSpan],
    base_font: &Font,
    mono_font: &Font,
    base_color: Hsla,
    bold_override: bool,
    cx: &App,
) -> (SharedString, Vec<TextRun>) {
    let theme = cx.global::<AppTheme>();
    let border_width = theme.style.border.width;
    let inline_code_bg = theme.colors.surface.sunken;
    let inline_code_color = theme.colors.text.primary;
    let link_color = theme.colors.accent.text;
    let mut combined = String::new();
    let mut runs = Vec::with_capacity(spans.len());

    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        combined.push_str(&span.text);
        let mut run_font = if span.code {
            mono_font.clone()
        } else {
            base_font.clone()
        };
        if span.bold || bold_override {
            run_font.weight = FontWeight::SEMIBOLD;
        }
        if span.italic {
            run_font.style = FontStyle::Italic;
        }
        let color = if span.link_url.is_some() {
            link_color
        } else if span.code {
            inline_code_color
        } else {
            base_color
        };
        let background_color = span.code.then_some(inline_code_bg);
        let underline = span.link_url.as_ref().map(|_| UnderlineStyle {
            thickness: border_width,
            color: Some(link_color),
            wavy: false,
        });
        let strikethrough = span.strikethrough.then_some(StrikethroughStyle {
            thickness: border_width,
            color: Some(base_color),
        });
        runs.push(TextRun {
            len: span.text.len(),
            font: run_font,
            color,
            background_color,
            underline,
            strikethrough,
        });
    }

    (SharedString::from(combined), runs)
}

fn styled_text_for_spans(
    id: ElementId,
    spans: &[InlineSpan],
    role: TypographyRole,
    base_color: Hsla,
    bold_override: bool,
    cx: &App,
) -> CachedStyledText {
    let theme = cx.global::<AppTheme>();
    let size_token = theme.style.default_size;
    let metrics = theme.style.typography(role, size_token);
    let code_metrics = theme.style.typography(TypographyRole::Code, size_token);
    let base_font = Font {
        weight: metrics.weight,
        ..font(metrics.family)
    };
    let mono_font = Font {
        weight: code_metrics.weight,
        ..font(code_metrics.family)
    };
    let (text, runs) =
        build_spans_runs(spans, &base_font, &mono_font, base_color, bold_override, cx);
    CachedStyledText::new(
        id,
        text,
        runs,
        scaled(metrics.size, cx),
        scaled(metrics.line_height, cx),
    )
}

pub fn render_markdown_block(
    id: ElementId,
    source: &Arc<str>,
    muted: bool,
    cx: &App,
) -> AnyElement {
    let blocks = parse_markdown_blocks_cached(source);
    let theme = cx.global::<AppTheme>();
    let size_token = theme.style.default_size;
    let gap = theme.style.space.control_gap;
    let padding_x = theme.style.space.control_padding_x;
    let panel_padding = theme.style.space.panel_padding;
    let radius_md = theme.style.radius.md;
    let border_subtle = theme.colors.border.subtle;
    let border_default = theme.colors.border.default;
    let surface_sunken = theme.colors.surface.sunken;
    let text_primary = theme.colors.text.primary;
    let text_secondary = theme.colors.text.secondary;
    let text_muted = theme.colors.text.muted;
    let base_color = if muted { text_secondary } else { text_primary };
    let code_metrics = theme.style.typography(TypographyRole::Code, size_token);
    let code_font = Font {
        weight: code_metrics.weight,
        ..font(code_metrics.family)
    };
    let code_font_size = scaled(code_metrics.size, cx);
    let code_line_height = scaled(code_metrics.line_height, cx);
    let source_hash = hash_str(source);

    let mut container = v_flex().id(id).w_full().min_w_0().gap(gap);
    for (block_index, block) in blocks.iter().enumerate() {
        let sub_id = ElementId::Name(SharedString::from(format!(
            "md-{source_hash:x}-{block_index}"
        )));
        match block {
            MarkdownBlock::Heading { level, spans } => {
                let role = match level {
                    1 => TypographyRole::PageTitle,
                    2 => TypographyRole::SectionTitle,
                    3 => TypographyRole::PanelTitle,
                    _ => TypographyRole::Body,
                };
                container = container.child(div().w_full().min_w_0().child(styled_text_for_spans(
                    sub_id, spans, role, base_color, true, cx,
                )));
            }
            MarkdownBlock::Paragraph { spans } => {
                container = container.child(div().w_full().min_w_0().child(styled_text_for_spans(
                    sub_id,
                    spans,
                    TypographyRole::Body,
                    base_color,
                    false,
                    cx,
                )));
            }
            MarkdownBlock::BulletItem { indent, spans } => {
                let indent_px = panel_padding * f32::from(*indent);
                container = container.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(gap)
                        .pl(indent_px)
                        .child(
                            typography(div().flex_shrink_0(), TypographyRole::Body, size_token, cx)
                                .text_color(text_muted)
                                .child("•"),
                        )
                        .child(div().flex_1().min_w_0().child(styled_text_for_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            base_color,
                            false,
                            cx,
                        ))),
                );
            }
            MarkdownBlock::OrderedItem {
                indent,
                number,
                spans,
            } => {
                let indent_px = panel_padding * f32::from(*indent);
                container = container.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(gap)
                        .pl(indent_px)
                        .child(
                            typography(div().flex_shrink_0(), TypographyRole::Body, size_token, cx)
                                .text_color(text_muted)
                                .child(format!("{number}.")),
                        )
                        .child(div().flex_1().min_w_0().child(styled_text_for_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            base_color,
                            false,
                            cx,
                        ))),
                );
            }
            MarkdownBlock::Blockquote { spans } => {
                container = container.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .border_l_2()
                        .border_color(border_default)
                        .pl(padding_x)
                        .child(styled_text_for_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            text_secondary,
                            false,
                            cx,
                        )),
                );
            }
            MarkdownBlock::HorizontalRule => {
                container = container.child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(border_subtle)
                        .my(gap / 2.0),
                );
            }
            MarkdownBlock::CodeBlock { lang, code } => {
                let copy_payload = code.clone();
                let copy_id = ElementId::Name(SharedString::from(format!(
                    "md-copy-{source_hash:x}-{block_index}"
                )));
                let code_run = TextRun {
                    len: code.len(),
                    font: code_font.clone(),
                    color: text_primary,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let code_element = CachedStyledText::new(
                    sub_id,
                    code.clone(),
                    vec![code_run],
                    code_font_size,
                    code_line_height,
                );
                container = container.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .rounded(radius_md)
                        .bg(surface_sunken)
                        .border_1()
                        .border_color(border_subtle)
                        .p(padding_x)
                        .gap(gap / 2.0)
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap(gap)
                                .child(div().when_some(lang.clone(), |slot, lang_label| {
                                    slot.child(
                                        typography(
                                            div(),
                                            TypographyRole::Metadata,
                                            Size::XSmall,
                                            cx,
                                        )
                                        .text_color(text_muted)
                                        .child(lang_label),
                                    )
                                }))
                                .child(
                                    IconButton::new(
                                        copy_id,
                                        concept(Concept::Copy),
                                        t!("design.copy_code"),
                                    )
                                    .with_size(Size::XSmall)
                                    .confirming(concept(Concept::Copied))
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_payload.to_string(),
                                            ));
                                        },
                                    ),
                                ),
                        )
                        .child(div().w_full().min_w_0().child(code_element)),
                );
            }
            MarkdownBlock::Table { headers, rows } => {
                let mut table_box = v_flex()
                    .w_full()
                    .min_w_0()
                    .rounded(radius_md)
                    .border_1()
                    .border_color(border_subtle)
                    .overflow_hidden();
                let mut header_row = h_flex()
                    .w_full()
                    .bg(surface_sunken)
                    .px(padding_x)
                    .py(gap / 2.0)
                    .gap(gap);
                for (column_index, cell_spans) in headers.iter().enumerate() {
                    let cell_id = ElementId::Name(SharedString::from(format!(
                        "md-th-{source_hash:x}-{block_index}-{column_index}"
                    )));
                    header_row =
                        header_row.child(div().flex_1().min_w_0().child(styled_text_for_spans(
                            cell_id,
                            cell_spans,
                            TypographyRole::Metadata,
                            text_primary,
                            true,
                            cx,
                        )));
                }
                table_box = table_box.child(header_row);
                for (row_index, row_cells) in rows.iter().enumerate() {
                    let mut body_row = h_flex()
                        .w_full()
                        .border_t_1()
                        .border_color(border_subtle)
                        .px(padding_x)
                        .py(gap / 2.0)
                        .gap(gap);
                    for (column_index, cell_spans) in row_cells.iter().enumerate() {
                        let cell_id = ElementId::Name(SharedString::from(format!(
                            "md-td-{source_hash:x}-{block_index}-{row_index}-{column_index}"
                        )));
                        body_row =
                            body_row.child(div().flex_1().min_w_0().child(styled_text_for_spans(
                                cell_id,
                                cell_spans,
                                TypographyRole::Body,
                                base_color,
                                false,
                                cx,
                            )));
                    }
                    table_box = table_box.child(body_row);
                }
                container = container.child(table_box);
            }
        }
    }

    container.into_any_element()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{
        MarkdownBlock, parse_inline_spans, parse_markdown_blocks, parse_markdown_blocks_cached,
    };

    #[test]
    fn parses_rich_markdown_blocks_accurately() {
        let sample = "# Heading\n\nParagraph with **bold**, *italic*, `code`, ~~del~~, and [link](https://example.com).\n\n- bullet one\n1. ordered one\n\n> quoted line\n\n---\n\n```rust\nfn main() {}\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        let blocks = parse_markdown_blocks(sample);
        assert!(matches!(
            blocks.first(),
            Some(MarkdownBlock::Heading { level: 1, .. })
        ));
        assert!(blocks.iter().any(|block| matches!(block, MarkdownBlock::CodeBlock { lang: Some(lang), .. } if lang.as_ref() == "rust")));
        assert!(blocks.iter().any(|block| matches!(block, MarkdownBlock::Table { headers, rows } if headers.len() == 2 && rows.len() == 1)));
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block, MarkdownBlock::HorizontalRule))
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block, MarkdownBlock::Blockquote { .. }))
        );
    }

    #[test]
    fn inline_parser_handles_cjk_and_unclosed_delimiters() {
        let spans = parse_inline_spans("中文**加粗**和`代码`以及未闭合*星号");
        assert!(
            spans
                .iter()
                .any(|span| span.bold && span.text.as_ref() == "加粗")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.code && span.text.as_ref() == "代码")
        );
        assert!(
            spans
                .iter()
                .any(|span| !span.italic && span.text.contains('*'))
        );
    }

    #[test]
    fn parsed_markdown_cache_returns_shared_arc_on_hit() {
        let source: Arc<str> = Arc::from("## Title\n\nHello **world**");
        let first = parse_markdown_blocks_cached(&source);
        let second = parse_markdown_blocks_cached(&source);
        assert!(Arc::ptr_eq(&first, &second));
    }
}
