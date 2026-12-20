use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, ClipboardItem, CursorStyle, Element,
    ElementId, FocusHandle, Font, FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, IndentAdjustment, InspectorElementId, InteractiveElement as _, IntoElement, LayoutId,
    LineFragment, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, SharedString, StrikethroughStyle, Style, Styled as _, TextAlign, TextRun,
    UnderlineStyle, Window, WrappedLine, div, fill, font, point, px, size,
};
use project_model::{SemanticSnapshot, SymbolScope};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept, status};
use crate::design::mention_picker::{
    InlineReferenceChip, InlineReferenceNeighbor, InlineReferenceSegment, ReferenceClick,
    inline_reference_leading_margin, inline_reference_trailing_margin,
    parse_inline_reference_segments, resolve_inline_reference,
};
use crate::design::{ActionButton, IconButton, StatusTone, scaled, typography};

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

#[derive(Clone)]
pub(crate) struct MarkdownReferenceContext<'a> {
    snapshot: Option<&'a SemanticSnapshot>,
    scope: &'a SymbolScope,
    on_click: Option<Rc<ReferenceClick>>,
    inline_references: Option<&'a HashMap<String, InlineReferenceChip>>,
}

impl<'a> MarkdownReferenceContext<'a> {
    pub(crate) fn new(
        snapshot: Option<&'a SemanticSnapshot>,
        scope: &'a SymbolScope,
        on_click: Option<Rc<ReferenceClick>>,
    ) -> Self {
        Self {
            snapshot,
            scope,
            on_click,
            inline_references: None,
        }
    }

    pub(crate) fn with_inline_references(
        mut self,
        inline_references: &'a HashMap<String, InlineReferenceChip>,
    ) -> Self {
        self.inline_references = Some(inline_references);
        self
    }

    fn chip(
        &self,
        source: &str,
        snapshot: &SemanticSnapshot,
        scope: &SymbolScope,
    ) -> InlineReferenceChip {
        if let Some(chip) = self
            .inline_references
            .and_then(|references| references.get(source))
        {
            return chip.clone();
        }
        resolve_inline_reference(source, snapshot, scope)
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
        alignments: Vec<TextAlign>,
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

        if let Some((marker, fence_lang)) = parse_fence_start(trimmed) {
            index += 1;
            let mut code_lines = Vec::new();
            while index < lines.len() {
                let candidate = lines[index];
                if candidate
                    .trim()
                    .strip_prefix(marker)
                    .is_some_and(|tail| tail.chars().all(|ch| marker.starts_with(ch)))
                {
                    index += 1;
                    break;
                }
                code_lines.push(candidate);
                index += 1;
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang: fence_lang.map(|lang| SharedString::from(lang.to_owned())),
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
            let alignments = split_table_cells(lines[index + 1].trim())
                .into_iter()
                .map(|cell| match (cell.starts_with(':'), cell.ends_with(':')) {
                    (true, true) => TextAlign::Center,
                    (false, true) => TextAlign::Right,
                    _ => TextAlign::Left,
                })
                .collect();
            let headers: Vec<_> = split_table_cells(trimmed)
                .into_iter()
                .map(parse_inline_spans)
                .collect();
            index += 2;
            let mut rows = Vec::new();
            while index < lines.len() && looks_like_table_row(lines[index].trim()) {
                let mut row: Vec<_> = split_table_cells(lines[index].trim())
                    .into_iter()
                    .map(parse_inline_spans)
                    .collect();
                row.resize_with(headers.len(), Vec::new);
                rows.push(row);
                index += 1;
            }
            blocks.push(MarkdownBlock::Table {
                headers,
                alignments,
                rows,
            });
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

fn parse_fence_start(trimmed: &str) -> Option<(&str, Option<&str>)> {
    let marker = trimmed.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let info = trimmed.trim_start_matches(marker);
    let count = trimmed.len() - info.len();
    if count < 3 || (marker == '`' && info.contains('`')) {
        return None;
    }
    Some((&trimmed[..count], info.split_whitespace().next()))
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

fn split_table_cells(trimmed: &str) -> Vec<&str> {
    let source = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let mut cells = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    for (index, ch) in source.char_indices() {
        if ch == '|' && !escaped {
            cells.push(source[start..index].trim());
            start = index + 1;
        }
        escaped = ch == '\\' && !escaped;
    }
    if start < source.len() {
        cells.push(source[start..].trim());
    }
    cells
}

pub fn parse_inline_spans(input: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut links_possible = true;
    let bytes = input.as_bytes();
    let mut index = 0usize;

    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(escaped) = rest.strip_prefix('\\').and_then(|tail| tail.chars().next())
            && escaped.is_ascii_punctuation()
        {
            plain.push(escaped);
            index += 2;
            continue;
        }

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

        if links_possible && rest.starts_with('[') {
            let Some(close_bracket) = rest[1..].find("](") else {
                links_possible = false;
                continue;
            };
            let label = &rest[1..1 + close_bracket];
            if !label.contains([']', '[', '\n']) {
                let Some(close_paren) = rest[1 + close_bracket + 2..].find(')') else {
                    links_possible = false;
                    continue;
                };
                let url = &rest[1 + close_bracket + 2..1 + close_bracket + 2 + close_paren];
                if !label.is_empty() && !url.is_empty() && !url.chars().any(char::is_whitespace) {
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
    if plain.is_empty() {
        return;
    }
    let taken = std::mem::take(plain);
    let mut plain_start = 0usize;
    let mut literal_start: Option<usize> = None;
    for (index, character) in taken.char_indices() {
        let literal_character = character.is_ascii()
            && !character.is_ascii_whitespace()
            && !character.is_ascii_control();
        if literal_character {
            if literal_start.is_none() {
                literal_start = Some(index);
            }
            continue;
        }
        if let Some(start) = literal_start.take() {
            let candidate = &taken[start..index];
            if looks_like_long_literal(candidate) {
                if start > plain_start {
                    spans.push(InlineSpan::plain(taken[plain_start..start].to_owned()));
                }
                spans.push(InlineSpan {
                    text: SharedString::from(candidate.to_owned()),
                    bold: false,
                    italic: false,
                    code: true,
                    strikethrough: false,
                    link_url: None,
                });
                plain_start = index;
            }
        }
    }
    if let Some(start) = literal_start {
        let candidate = &taken[start..];
        if looks_like_long_literal(candidate) {
            if start > plain_start {
                spans.push(InlineSpan::plain(taken[plain_start..start].to_owned()));
            }
            spans.push(InlineSpan {
                text: SharedString::from(candidate.to_owned()),
                bold: false,
                italic: false,
                code: true,
                strikethrough: false,
                link_url: None,
            });
            plain_start = taken.len();
        }
    }
    if plain_start < taken.len() {
        spans.push(InlineSpan::plain(taken[plain_start..].to_owned()));
    }
}

fn looks_like_long_literal(text: &str) -> bool {
    if text.len() < 28 {
        return false;
    }
    let has_alphanumeric = text.bytes().any(|byte| byte.is_ascii_alphanumeric());
    let has_separator = text.bytes().any(|byte| {
        matches!(
            byte,
            b'/' | b'\\'
                | b'.'
                | b'_'
                | b':'
                | b'?'
                | b'#'
                | b'='
                | b'&'
                | b'%'
                | b'@'
                | b'~'
                | b'-'
        )
    });
    has_alphanumeric && (has_separator || text.len() >= 40)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StyledBlockKey {
    text_hash: u64,
    text_len: usize,
    runs_hash: u64,
    width_bits: u32,
    scale_factor_bits: u32,
    font_size_bits: u32,
    line_height_bits: u32,
}

#[derive(Clone)]
struct CachedStyledLines {
    lines: Arc<Vec<WrappedLine>>,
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

    fn get(&mut self, key: StyledBlockKey) -> Option<(Arc<Vec<WrappedLine>>, Pixels)> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used_tick = tick;
        Some((entry.lines.clone(), entry.total_height))
    }

    fn insert(&mut self, key: StyledBlockKey, lines: Arc<Vec<WrappedLine>>, total_height: Pixels) {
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

fn hash_runs(runs: &[TextRun]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for run in runs {
        run.len.hash(&mut hasher);
        run.font.hash(&mut hasher);
        run.color.hash(&mut hasher);
        run.background_color.hash(&mut hasher);
        run.underline.hash(&mut hasher);
        run.strikethrough.hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSelectionPoint {
    segment: SharedString,
    offset: usize,
}

impl TextSelectionPoint {
    pub fn new(segment: impl Into<SharedString>, offset: usize) -> Self {
        Self {
            segment: segment.into(),
            offset,
        }
    }

    pub fn segment(&self) -> &SharedString {
        &self.segment
    }

    pub fn offset(&self) -> usize {
        self.offset
    }
}

#[derive(Clone)]
pub struct ChatTextSegment {
    key: SharedString,
    bounds: Bounds<Pixels>,
    text: SharedString,
    lines: Arc<Vec<WrappedLine>>,
    line_height: Pixels,
    align: TextAlign,
    inline: bool,
    block: Option<SharedString>,
}

impl ChatTextSegment {
    pub fn new(
        key: impl Into<SharedString>,
        text: impl Into<SharedString>,
        bounds: Bounds<Pixels>,
        lines: Arc<Vec<WrappedLine>>,
        line_height: Pixels,
        align: TextAlign,
    ) -> Self {
        Self {
            key: key.into(),
            bounds,
            text: text.into(),
            lines,
            line_height,
            align,
            inline: false,
            block: None,
        }
    }

    pub fn inline_text(
        key: impl Into<SharedString>,
        text: impl Into<SharedString>,
        bounds: Bounds<Pixels>,
        line_height: Pixels,
    ) -> Self {
        Self {
            key: key.into(),
            bounds,
            text: text.into(),
            lines: Arc::new(Vec::new()),
            line_height,
            align: TextAlign::Left,
            inline: true,
            block: None,
        }
    }

    pub fn in_block(mut self, block: impl Into<SharedString>) -> Self {
        self.block = Some(block.into());
        self
    }

    pub fn block_key(&self) -> Option<&SharedString> {
        self.block.as_ref()
    }

    pub fn key(&self) -> &SharedString {
        &self.key
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn byte_offset_at(&self, position: Point<Pixels>) -> usize {
        if self.inline {
            return self.inline_byte_offset_at(position);
        }
        if self.text.is_empty() || self.lines.is_empty() {
            return 0;
        }
        if position.y < self.bounds.top() {
            return 0;
        }
        if position.y >= self.bounds.bottom() {
            return self.text.len();
        }
        let line_height = self.line_height;
        if f32::from(line_height) <= 0. {
            return 0;
        }
        let mut cursor_y = self.bounds.top();
        let mut line_start_ix = 0usize;
        for wrapped_line in self.lines.iter() {
            let line_block_height = wrapped_line.size(line_height).height;
            let line_bottom = cursor_y + line_block_height;
            if position.y < line_bottom {
                let local_y = (position.y - cursor_y).max(Pixels::ZERO);
                let visual_index =
                    ((local_y / line_height) as usize).min(wrapped_line.wrap_boundaries().len());
                let visual_spans = wrapped_line_visual_spans(wrapped_line);
                let (visual_start, visual_end) = visual_spans
                    .get(visual_index)
                    .copied()
                    .unwrap_or((Pixels::ZERO, wrapped_line.width()));
                let align_shift = aligned_subline_offset(
                    self.align,
                    self.bounds.size.width,
                    visual_start,
                    visual_end,
                );
                let local = point(position.x - self.bounds.left() - align_shift, local_y);
                let index = match wrapped_line.closest_index_for_position(local, line_height) {
                    Ok(index) | Err(index) => index,
                };
                let offset = line_start_ix.saturating_add(index);
                return clamp_char_boundary(&self.text, offset);
            }
            cursor_y = line_bottom;
            line_start_ix = line_start_ix
                .saturating_add(wrapped_line.len())
                .saturating_add(1);
        }
        self.text.len()
    }

    fn inline_byte_offset_at(&self, position: Point<Pixels>) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        if position.x <= self.bounds.left() {
            return 0;
        }
        if position.x >= self.bounds.right() {
            return self.text.len();
        }
        let width = f32::from(self.bounds.size.width);
        if width <= 0. {
            return 0;
        }
        let total_chars = self.text.chars().count();
        if total_chars == 0 {
            return 0;
        }
        let ratio = (f32::from(position.x - self.bounds.left()) / width).clamp(0., 1.);
        let target = ((ratio * total_chars as f32).round() as usize).min(total_chars);
        self.text
            .char_indices()
            .nth(target)
            .map(|(offset, _)| offset)
            .unwrap_or(self.text.len())
    }

    pub fn selection_rects(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        if self.inline {
            let total_chars = self.text.chars().count();
            if total_chars == 0 || range.start >= range.end {
                return Vec::new();
            }
            let start_chars = self
                .text
                .get(..range.start)
                .map(|text| text.chars().count())
                .unwrap_or(0)
                .min(total_chars);
            let end_chars = self
                .text
                .get(..range.end)
                .map(|text| text.chars().count())
                .unwrap_or(total_chars)
                .min(total_chars);
            if end_chars <= start_chars {
                return Vec::new();
            }
            let width = self.bounds.size.width;
            let start_x = self.bounds.left()
                + width * (start_chars as f32 / total_chars as f32);
            let end_x = self.bounds.left() + width * (end_chars as f32 / total_chars as f32);
            return vec![Bounds::from_corners(
                point(start_x, self.bounds.top()),
                point(end_x, self.bounds.bottom()),
            )];
        }
        selection_rects_for_lines(
            self.bounds,
            self.lines.as_slice(),
            self.line_height,
            self.align,
            range,
        )
    }
}

struct SelectionSpan {
    start_index: usize,
    start_offset: usize,
    end_index: usize,
    end_offset: usize,
}

#[derive(Default)]
pub struct ChatTextSelection {
    segments: Vec<ChatTextSegment>,
    anchor: Option<TextSelectionPoint>,
    focus: Option<TextSelectionPoint>,
    dragging: bool,
}

impl ChatTextSelection {
    pub fn begin_frame(&mut self) {
        self.segments.clear();
    }

    pub fn register_segment(&mut self, segment: ChatTextSegment) {
        if let Some(existing) = self
            .segments
            .iter_mut()
            .find(|item| item.key == segment.key)
        {
            *existing = segment;
        } else {
            self.segments.push(segment);
        }
    }

    pub fn segments(&self) -> &[ChatTextSegment] {
        &self.segments
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn stop_dragging(&mut self) {
        self.dragging = false;
    }

    pub fn segment(&self, key: &str) -> Option<&ChatTextSegment> {
        self.segments
            .iter()
            .find(|segment| segment.key.as_ref() == key)
    }

    pub fn segment_index(&self, key: &str) -> Option<usize> {
        self.segments
            .iter()
            .position(|segment| segment.key.as_ref() == key)
    }

    pub fn set_selection(
        &mut self,
        anchor: TextSelectionPoint,
        focus: TextSelectionPoint,
        dragging: bool,
    ) {
        self.anchor = Some(anchor);
        self.focus = Some(focus);
        self.dragging = dragging;
    }

    pub fn press(&mut self, key: &str, offset: usize, click_count: usize, extend: bool) {
        let Some(segment) = self.segment(key) else {
            return;
        };
        let offset = clamp_char_boundary(&segment.text, offset);
        let point = TextSelectionPoint::new(segment.key.clone(), offset);
        if extend && self.anchor.is_some() {
            self.focus = Some(point);
            self.dragging = true;
            return;
        }
        match click_count {
            0 | 1 => self.set_selection(point.clone(), point, true),
            2 => self.select_word_at(key, offset),
            _ => self.select_segment(key),
        }
    }

    pub fn select_word_at(&mut self, key: &str, offset: usize) {
        let Some(segment) = self.segment(key) else {
            return;
        };
        let range = word_range_in_text(&segment.text, offset);
        let segment_key = segment.key.clone();
        self.set_selection(
            TextSelectionPoint::new(segment_key.clone(), range.start),
            TextSelectionPoint::new(segment_key, range.end),
            false,
        );
    }

    pub fn select_segment(&mut self, key: &str) {
        let Some(segment) = self.segment(key) else {
            return;
        };
        let len = segment.text.len();
        let segment_key = segment.key.clone();
        self.set_selection(
            TextSelectionPoint::new(segment_key.clone(), 0),
            TextSelectionPoint::new(segment_key, len),
            false,
        );
    }

    pub fn contains_point(&self, position: Point<Pixels>) -> bool {
        self.segments
            .iter()
            .any(|segment| segment.bounds.contains(&position))
    }

    pub fn segment_offset(&self, key: &str, position: Point<Pixels>) -> Option<usize> {
        self.segment(key)
            .map(|segment| segment.byte_offset_at(position))
    }

    pub fn nearest_selection_point(&self, position: Point<Pixels>) -> Option<TextSelectionPoint> {
        if self.segments.is_empty() {
            return None;
        }
        if let Some(segment) = self
            .segments
            .iter()
            .find(|segment| segment.bounds.contains(&position))
        {
            return Some(TextSelectionPoint::new(
                segment.key.clone(),
                segment.byte_offset_at(position),
            ));
        }
        let mut band_candidate: Option<(&ChatTextSegment, Pixels)> = None;
        for segment in &self.segments {
            if position.y < segment.bounds.top() || position.y > segment.bounds.bottom() {
                continue;
            }
            let horizontal_distance = if position.x < segment.bounds.left() {
                segment.bounds.left() - position.x
            } else if position.x > segment.bounds.right() {
                position.x - segment.bounds.right()
            } else {
                Pixels::ZERO
            };
            if band_candidate.is_none_or(|(_, best)| horizontal_distance < best) {
                band_candidate = Some((segment, horizontal_distance));
            }
        }
        if let Some((segment, _)) = band_candidate {
            return Some(TextSelectionPoint::new(
                segment.key.clone(),
                segment.byte_offset_at(position),
            ));
        }
        let mut nearest: Option<(&ChatTextSegment, Pixels, bool)> = None;
        for segment in &self.segments {
            let (distance, before) = if position.y < segment.bounds.top() {
                (segment.bounds.top() - position.y, true)
            } else if position.y > segment.bounds.bottom() {
                (position.y - segment.bounds.bottom(), false)
            } else {
                continue;
            };
            if nearest.is_none_or(|(_, best, _)| distance < best) {
                nearest = Some((segment, distance, before));
            }
        }
        match nearest {
            Some((segment, _, true)) => Some(TextSelectionPoint::new(segment.key.clone(), 0)),
            Some((segment, _, false)) => Some(TextSelectionPoint::new(
                segment.key.clone(),
                segment.text.len(),
            )),
            None => self
                .segments
                .first()
                .map(|segment| TextSelectionPoint::new(segment.key.clone(), 0)),
        }
    }

    pub fn update_drag(&mut self, position: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let Some(point) = self.nearest_selection_point(position) else {
            return false;
        };
        if self.focus.as_ref() == Some(&point) {
            return false;
        }
        self.focus = Some(point);
        true
    }

    fn ordered_span(&self) -> Option<SelectionSpan> {
        let anchor = self.anchor.as_ref()?;
        let focus = self.focus.as_ref()?;
        let anchor_index = self.segment_index(anchor.segment.as_ref())?;
        let focus_index = self.segment_index(focus.segment.as_ref())?;
        let anchor_segment = self.segments.get(anchor_index)?;
        let focus_segment = self.segments.get(focus_index)?;
        let anchor_offset = clamp_char_boundary(&anchor_segment.text, anchor.offset);
        let focus_offset = clamp_char_boundary(&focus_segment.text, focus.offset);
        let anchor_position = (anchor_index, anchor_offset);
        let focus_position = (focus_index, focus_offset);
        let (start, end) = if anchor_position <= focus_position {
            (anchor_position, focus_position)
        } else {
            (focus_position, anchor_position)
        };
        Some(SelectionSpan {
            start_index: start.0,
            start_offset: start.1,
            end_index: end.0,
            end_offset: end.1,
        })
    }

    pub fn selection_range_for(&self, key: &str) -> Option<Range<usize>> {
        let span = self.ordered_span()?;
        let index = self.segment_index(key)?;
        let segment = self.segments.get(index)?;
        let len = segment.text.len();
        let (start, end) = if span.start_index == span.end_index {
            if index != span.start_index {
                return None;
            }
            (span.start_offset.min(len), span.end_offset.min(len))
        } else if index == span.start_index {
            (span.start_offset.min(len), len)
        } else if index == span.end_index {
            (0, span.end_offset.min(len))
        } else if index > span.start_index && index < span.end_index {
            (0, len)
        } else {
            return None;
        };
        let start = clamp_char_boundary(&segment.text, start);
        let end = clamp_char_boundary(&segment.text, end);
        if end <= start { None } else { Some(start..end) }
    }

    pub fn selected_text(&self) -> String {
        let Some(span) = self.ordered_span() else {
            return String::new();
        };
        let mut output = String::new();
        let mut previous_block: Option<&SharedString> = None;
        for (index, segment) in self.segments.iter().enumerate() {
            if index < span.start_index || index > span.end_index {
                continue;
            }
            let Some(range) = self.selection_range_for(segment.key.as_ref()) else {
                continue;
            };
            let segment_text: &str = segment.text.as_ref();
            let Some(text) = segment_text.get(range) else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            let same_block = matches!(
                (previous_block, segment.block_key()),
                (Some(previous), Some(current)) if previous == current
            );
            if !output.is_empty() && !same_block {
                output.push('\n');
            }
            output.push_str(text);
            previous_block = segment.block_key();
        }
        output
    }

    pub fn has_non_empty_selection(&self) -> bool {
        !self.selected_text().is_empty()
    }
}

#[derive(Clone)]
pub struct ChatTextSelectionHandle {
    state: Rc<RefCell<ChatTextSelection>>,
    focus_handle: Option<FocusHandle>,
}

impl ChatTextSelectionHandle {
    pub fn new(focus_handle: FocusHandle) -> Self {
        Self {
            state: Rc::new(RefCell::new(ChatTextSelection::default())),
            focus_handle: Some(focus_handle),
        }
    }

    pub fn detached() -> Self {
        Self {
            state: Rc::new(RefCell::new(ChatTextSelection::default())),
            focus_handle: None,
        }
    }

    pub fn begin_frame(&self) {
        self.state.borrow_mut().begin_frame();
    }

    pub fn register_segment(&self, segment: ChatTextSegment) {
        self.state.borrow_mut().register_segment(segment);
    }

    pub fn selection_range_for(&self, key: &str) -> Option<Range<usize>> {
        self.state.borrow().selection_range_for(key)
    }

    pub fn selected_text(&self) -> String {
        self.state.borrow().selected_text()
    }

    pub fn has_non_empty_selection(&self) -> bool {
        self.state.borrow().has_non_empty_selection()
    }

    pub fn clear(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let had_selection = state.anchor.is_some() || state.focus.is_some() || state.dragging;
        state.clear();
        had_selection
    }

    pub fn is_dragging(&self) -> bool {
        self.state.borrow().is_dragging()
    }

    pub fn stop_dragging(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let was_dragging = state.is_dragging();
        state.stop_dragging();
        was_dragging
    }

    pub fn contains_point(&self, position: Point<Pixels>) -> bool {
        self.state.borrow().contains_point(position)
    }

    pub fn segment_offset(&self, key: &str, position: Point<Pixels>) -> Option<usize> {
        self.state.borrow().segment_offset(key, position)
    }

    pub fn press(&self, key: &str, offset: usize, click_count: usize, extend: bool) {
        self.state
            .borrow_mut()
            .press(key, offset, click_count, extend);
    }

    pub fn update_drag(&self, position: Point<Pixels>) -> bool {
        self.state.borrow_mut().update_drag(position)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus_handle) = &self.focus_handle {
            window.focus(focus_handle, cx);
        }
    }
}

pub struct ChatSelectionEventLayer {
    selection: ChatTextSelectionHandle,
}

impl ChatSelectionEventLayer {
    pub fn new(selection: ChatTextSelectionHandle) -> Self {
        Self { selection }
    }
}

impl Element for ChatSelectionEventLayer {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), None, cx), ())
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
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let selection = self.selection.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _cx| {
            if !phase.bubble() || event.button != MouseButton::Left {
                return;
            }
            if !selection.has_non_empty_selection() {
                return;
            }
            if selection.contains_point(event.position) {
                return;
            }
            if selection.clear() {
                window.refresh();
            }
        });
        let selection = self.selection.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _cx| {
            if !phase.bubble() || !selection.is_dragging() {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                selection.stop_dragging();
                return;
            }
            if selection.update_drag(event.position) {
                window.refresh();
            }
        });
        let selection = self.selection.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, _cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                selection.stop_dragging();
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordClass {
    Word,
    Whitespace,
    Other,
}

impl WordClass {
    fn of(character: char) -> Self {
        if character == '_' || character.is_alphanumeric() {
            Self::Word
        } else if character.is_whitespace() {
            Self::Whitespace
        } else {
            Self::Other
        }
    }
}

pub fn word_range_in_text(text: &str, offset: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let mut cursor = clamp_char_boundary(text, offset);
    if cursor == text.len() {
        cursor = text
            .get(..cursor)
            .and_then(|prefix| prefix.char_indices().next_back())
            .map_or(0, |(index, _)| index);
    }
    let Some(character) = text.get(cursor..).and_then(|rest| rest.chars().next()) else {
        return cursor..cursor;
    };
    let class = WordClass::of(character);
    if class == WordClass::Other {
        return cursor..cursor + character.len_utf8();
    }
    let start = text
        .get(..cursor)
        .unwrap_or_default()
        .chars()
        .rev()
        .take_while(|previous| WordClass::of(*previous) == class)
        .fold(cursor, |offset, previous| offset - previous.len_utf8());
    let end = cursor + character.len_utf8();
    let end = text
        .get(end..)
        .unwrap_or_default()
        .chars()
        .take_while(|next| WordClass::of(*next) == class)
        .fold(end, |offset, next| offset + next.len_utf8());
    start..end
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn wrapped_line_subline_starts(wrapped_line: &WrappedLine) -> Vec<usize> {
    let layout = &wrapped_line.unwrapped_layout;
    let mut starts = Vec::with_capacity(wrapped_line.wrap_boundaries().len() + 1);
    starts.push(0);
    for boundary in wrapped_line.wrap_boundaries() {
        let index = layout
            .runs
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix))
            .map_or(wrapped_line.len(), |glyph| glyph.index);
        starts.push(index.min(wrapped_line.len()));
    }
    starts
}

fn wrapped_line_subline_spans(wrapped_line: &WrappedLine) -> Vec<(usize, usize)> {
    let starts = wrapped_line_subline_starts(wrapped_line);
    let mut spans = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| wrapped_line.len())
            .max(start);
        spans.push((start, end));
    }
    spans
}

fn wrapped_line_visual_spans(wrapped_line: &WrappedLine) -> Vec<(Pixels, Pixels)> {
    let layout = &wrapped_line.unwrapped_layout;
    let mut starts = Vec::with_capacity(wrapped_line.wrap_boundaries().len() + 1);
    starts.push(Pixels::ZERO);
    for boundary in wrapped_line.wrap_boundaries() {
        let start = layout
            .runs
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix))
            .map_or(layout.width, |glyph| glyph.position.x);
        starts.push(start);
    }
    let mut spans = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts
            .get(index + 1)
            .copied()
            .unwrap_or(layout.width)
            .max(start);
        spans.push((start, end));
    }
    spans
}

fn aligned_subline_offset(
    align: TextAlign,
    available_width: Pixels,
    subline_start: Pixels,
    subline_end: Pixels,
) -> Pixels {
    let line_width = subline_end - subline_start;
    match align {
        TextAlign::Left => Pixels::ZERO,
        TextAlign::Center => (available_width - line_width) / 2.,
        TextAlign::Right => available_width - line_width,
    }
}

fn selection_rects_for_lines(
    bounds: Bounds<Pixels>,
    lines: &[WrappedLine],
    line_height: Pixels,
    align: TextAlign,
    range: Range<usize>,
) -> Vec<Bounds<Pixels>> {
    let mut rects = Vec::new();
    if range.is_empty() || line_height <= Pixels::ZERO {
        return rects;
    }
    let mut cursor_y = bounds.top();
    let mut line_start_ix = 0usize;
    for wrapped_line in lines {
        let line_len = wrapped_line.len();
        let line_end_ix = line_start_ix.saturating_add(line_len);
        let line_block_height = wrapped_line.size(line_height).height;
        if line_len > 0 && range.start < line_end_ix && range.end > line_start_ix {
            let local_start = range.start.saturating_sub(line_start_ix).min(line_len);
            let local_end = range.end.saturating_sub(line_start_ix).min(line_len);
            if local_end > local_start {
                let byte_spans = wrapped_line_subline_spans(wrapped_line);
                let visual_spans = wrapped_line_visual_spans(wrapped_line);
                let subline_count = byte_spans.len().max(visual_spans.len());
                for subline_index in 0..subline_count {
                    let Some((subline_start, subline_end)) = byte_spans.get(subline_index).copied()
                    else {
                        continue;
                    };
                    let Some((visual_start, visual_end)) = visual_spans.get(subline_index).copied()
                    else {
                        continue;
                    };
                    let full_subline = local_start <= subline_start
                        && local_end >= subline_end
                        && subline_end > subline_start;
                    let selected_start = local_start.max(subline_start);
                    let selected_end = local_end.min(subline_end);
                    if !full_subline && selected_end <= selected_start {
                        continue;
                    }
                    let subline_y = cursor_y + line_height * subline_index as f32;
                    let rect = if full_subline {
                        Bounds::from_corners(
                            point(bounds.left(), subline_y),
                            point(bounds.right(), subline_y + line_height),
                        )
                    } else {
                        let start_x = if selected_start <= subline_start {
                            Pixels::ZERO
                        } else {
                            wrapped_line
                                .position_for_index(selected_start, line_height)
                                .map_or(Pixels::ZERO, |position| position.x)
                        };
                        let end_x = if selected_end >= subline_end {
                            visual_end - visual_start
                        } else {
                            wrapped_line
                                .position_for_index(selected_end, line_height)
                                .map_or(visual_end - visual_start, |position| position.x)
                        };
                        let align_shift = aligned_subline_offset(
                            align,
                            bounds.size.width,
                            visual_start,
                            visual_end,
                        );
                        let left = bounds.left() + align_shift + start_x;
                        let right = bounds.left() + align_shift + end_x;
                        Bounds::from_corners(
                            point(left, subline_y),
                            point(right.max(left), subline_y + line_height),
                        )
                    };
                    if rect.size.width > Pixels::ZERO {
                        rects.push(rect);
                    }
                }
            }
        }
        cursor_y += line_block_height;
        line_start_ix = line_end_ix.saturating_add(1);
    }
    rects
}

pub struct CachedStyledText {
    id: ElementId,
    align: TextAlign,
    text: SharedString,
    runs: Arc<Vec<TextRun>>,
    runs_hash: u64,
    font_size: Pixels,
    line_height: Pixels,
    fit_content: bool,
    selection: Option<ChatTextSelectionHandle>,
    segment_key: Option<SharedString>,
    selection_block: Option<SharedString>,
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
            align: TextAlign::Left,
            text,
            runs: Arc::new(runs),
            runs_hash,
            font_size,
            line_height,
            fit_content: false,
            selection: None,
            segment_key: None,
            selection_block: None,
        }
    }

    pub fn fit_content(mut self) -> Self {
        self.fit_content = true;
        self
    }

    pub fn with_selection(mut self, selection: &ChatTextSelectionHandle) -> Self {
        self.segment_key = Some(SharedString::from(self.id.to_string()));
        self.selection = Some(selection.clone());
        self
    }

    pub fn with_selection_in_block(
        mut self,
        selection: &ChatTextSelectionHandle,
        block: impl Into<SharedString>,
    ) -> Self {
        self.segment_key = Some(SharedString::from(self.id.to_string()));
        self.selection = Some(selection.clone());
        self.selection_block = Some(block.into());
        self
    }

    fn segment_key(&self) -> SharedString {
        self.segment_key
            .clone()
            .unwrap_or_else(|| SharedString::from(self.id.to_string()))
    }
}

pub struct CachedStyledLayoutState {
    lines: Rc<RefCell<Arc<Vec<WrappedLine>>>>,
    line_height: Pixels,
}

impl Element for CachedStyledText {
    type RequestLayoutState = CachedStyledLayoutState;
    type PrepaintState = Option<Hitbox>;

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
        let fit_content = self.fit_content;

        let shared_lines: Rc<RefCell<Arc<Vec<WrappedLine>>>> =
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
                    .max(px(1.0));
                let cache_key = StyledBlockKey {
                    text_hash,
                    text_len,
                    runs_hash,
                    width_bits: f32::from(wrap_width).to_bits(),
                    scale_factor_bits: window.scale_factor().to_bits(),
                    font_size_bits,
                    line_height_bits,
                };
                if let Some((cached_lines, cached_height)) =
                    SHAPED_STYLED_CACHE.with(|cache| cache.borrow_mut().get(cache_key))
                {
                    let content_width = if fit_content {
                        cached_lines
                            .iter()
                            .map(|line| line.size(line_height).width)
                            .fold(Pixels::ZERO, |width, line_width| width.max(line_width))
                            .min(wrap_width)
                    } else {
                        wrap_width
                    };
                    *shared_lines.borrow_mut() = cached_lines;
                    return size(content_width, cached_height);
                }

                let wrapped = match window.text_system().shape_text(
                    text.clone(),
                    font_size,
                    &runs,
                    Some(wrap_width),
                    None,
                ) {
                    Ok(lines) => lines,
                    Err(error) => {
                        logging::warn!(reason = ?error, "failed to lay out Markdown");
                        *shared_lines.borrow_mut() = Arc::new(Vec::new());
                        return size(wrap_width, line_height);
                    }
                };
                let final_height = wrapped
                    .iter()
                    .fold(Pixels::ZERO, |height, line| {
                        height + line.size(line_height).height
                    })
                    .max(line_height);
                let content_width = if fit_content {
                    wrapped
                        .iter()
                        .map(|line| line.size(line_height).width)
                        .fold(Pixels::ZERO, |width, line_width| width.max(line_width))
                        .min(wrap_width)
                } else {
                    wrap_width
                };
                let lines_arc = Arc::new(wrapped.into_vec());
                SHAPED_STYLED_CACHE.with(|cache| {
                    cache
                        .borrow_mut()
                        .insert(cache_key, lines_arc.clone(), final_height);
                });
                *shared_lines.borrow_mut() = lines_arc;
                size(content_width, final_height)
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
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let selection = self.selection.as_ref().cloned()?;
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let lines = request_layout.lines.borrow().clone();
        let mut segment = ChatTextSegment::new(
            self.segment_key(),
            self.text.clone(),
            bounds,
            lines,
            request_layout.line_height,
            self.align,
        );
        if let Some(block) = self.selection_block.as_ref() {
            segment = segment.in_block(block.clone());
        }
        selection.register_segment(segment);
        Some(hitbox)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_height = request_layout.line_height;
        let lines = request_layout.lines.borrow().clone();
        let segment_key = self.segment_key();
        let selection_range = self
            .selection
            .as_ref()
            .and_then(|selection| selection.selection_range_for(segment_key.as_ref()));
        if let (Some(selection), Some(hitbox)) = (self.selection.as_ref(), prepaint.as_ref()) {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
            let event_selection = selection.clone();
            let event_hitbox = hitbox.clone();
            let event_key = segment_key.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble()
                    || event.button != MouseButton::Left
                    || !event_hitbox.is_hovered(window)
                {
                    return;
                }
                let Some(offset) =
                    event_selection.segment_offset(event_key.as_ref(), event.position)
                else {
                    return;
                };
                event_selection.focus(window, cx);
                event_selection.press(
                    event_key.as_ref(),
                    offset,
                    event.click_count,
                    event.modifiers.shift,
                );
                window.refresh();
            });
        }
        let mut cursor_y = bounds.origin.y;
        for wrapped_line in lines.iter() {
            let origin = point(bounds.origin.x, cursor_y);
            if let Err(error) = wrapped_line.paint_background(
                origin,
                line_height,
                self.align,
                Some(bounds),
                window,
                cx,
            ) {
                logging::trace!(reason = ?error, "cached styled text background skipped");
            }
            cursor_y += wrapped_line.size(line_height).height;
        }
        if let Some(range) = selection_range {
            let color = cx.global::<AppTheme>().colors.accent.subtle;
            for rect in
                selection_rects_for_lines(bounds, lines.as_slice(), line_height, self.align, range)
            {
                window.paint_quad(fill(rect, color));
            }
        }
        let mut cursor_y = bounds.origin.y;
        for wrapped_line in lines.iter() {
            let origin = point(bounds.origin.x, cursor_y);
            if let Err(error) =
                wrapped_line.paint(origin, line_height, self.align, Some(bounds), window, cx)
            {
                logging::trace!(reason = ?error, "cached styled text paint skipped");
            }
            cursor_y += wrapped_line.size(line_height).height;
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

pub fn styled_plain_text(
    id: ElementId,
    text: impl Into<SharedString>,
    role: TypographyRole,
    color: Hsla,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> CachedStyledText {
    let text = text.into();
    let theme = cx.global::<AppTheme>();
    let size_token = theme.style.default_size;
    let metrics = theme.style.typography(role, size_token);
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight: metrics.weight,
            ..font(metrics.family)
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let element = CachedStyledText::new(
        id,
        text,
        vec![run],
        scaled(metrics.size, cx),
        scaled(metrics.line_height, cx),
    );
    match selection {
        Some(selection) => element.with_selection(selection),
        None => element,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "The alert keeps its message, detail, tone, action, close affordance and selection explicit."
)]
pub fn selectable_alert(
    id: ElementId,
    message: SharedString,
    detail: Option<SharedString>,
    tone: StatusTone,
    action: Option<ActionButton>,
    close: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let metrics = theme.style.size_metrics(size);
    let color = tone.color(theme);
    let border_width = theme.style.border.width;
    let parent_id = Arc::new(id.clone());
    let single_line = detail.is_none();
    let message_id = ElementId::NamedChild(parent_id.clone(), "message".into());
    let message_text = styled_plain_text(
        message_id,
        message,
        TypographyRole::Body,
        theme.colors.text.primary,
        selection,
        cx,
    );
    let message_icon = Icon::new(status(tone))
        .with_size(metrics.icon)
        .text_color(color);
    let message_row = h_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .when(single_line, |row| row.items_center())
        .when(!single_line, |row| row.items_start())
        .child(message_icon)
        .child(div().flex_1().min_w_0().child(message_text));
    let mut body = v_flex()
        .flex_1()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .child(message_row);
    if let Some(detail) = detail {
        let detail_id = ElementId::NamedChild(parent_id.clone(), "detail".into());
        body = body.child(div().min_w_0().child(styled_plain_text(
            detail_id,
            detail,
            TypographyRole::Body,
            theme.colors.text.secondary,
            selection,
            cx,
        )));
    }
    let close = close.map(|on_close| {
        let close_id = ElementId::NamedChild(parent_id.clone(), "close".into());
        div().flex_shrink_0().child(
            IconButton::new(close_id, concept(Concept::Close), t!("shell.action.close"))
                .with_size(Size::Small)
                .on_click(move |event, window, cx| on_close(event, window, cx)),
        )
    });
    let content = h_flex()
        .flex_1()
        .min_w_0()
        .when(single_line, |row| row.items_center())
        .when(!single_line, |row| row.items_start())
        .gap(theme.style.space.control_gap)
        .pt(theme.style.space.control_gap)
        .pb(theme.style.space.control_gap)
        .pr(theme.style.space.panel_padding)
        .pl((theme.style.space.panel_padding - border_width * 2.).max(Pixels::ZERO))
        .rounded(theme.style.radius.md)
        .border_t(border_width)
        .border_r(border_width)
        .border_b(border_width)
        .border_color(theme.colors.border.subtle)
        .child(body)
        .when_some(action, |row, action| row.child(action))
        .when_some(close, |row, close| row.child(close));
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .bg(theme.surface_tint(color))
        .rounded(theme.style.radius.md)
        .border_l(border_width * 3.)
        .border_color(color)
        .child(content)
        .into_any_element()
}

fn styled_text_for_spans(
    id: ElementId,
    spans: &[InlineSpan],
    role: TypographyRole,
    base_color: Hsla,
    bold_override: bool,
    selection: Option<&ChatTextSelectionHandle>,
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
    let element = CachedStyledText::new(
        id,
        text,
        runs,
        scaled(metrics.size, cx),
        scaled(metrics.line_height, cx),
    );
    match selection {
        Some(selection) => element.with_selection(selection),
        None => element,
    }
}

enum InlineRenderPiece {
    Spans(Vec<InlineSpan>),
    Reference {
        source: String,
        chip: InlineReferenceChip,
    },
}

fn spans_first_char(spans: &[InlineSpan]) -> Option<char> {
    spans.iter().find_map(|span| span.text.chars().next())
}

fn spans_last_char(spans: &[InlineSpan]) -> Option<char> {
    spans
        .iter()
        .rev()
        .find_map(|span| span.text.chars().next_back())
}

fn spans_neighbor(spans: &[InlineSpan], from_end: bool) -> InlineReferenceNeighbor {
    let character = if from_end {
        spans_last_char(spans)
    } else {
        spans_first_char(spans)
    };
    character.map_or(InlineReferenceNeighbor::Boundary, InlineReferenceNeighbor::Text)
}

fn inline_piece_neighbors(
    pieces: &[InlineRenderPiece],
) -> Vec<(InlineReferenceNeighbor, InlineReferenceNeighbor)> {
    (0..pieces.len())
        .map(|index| {
            let before = match index.checked_sub(1).and_then(|previous| pieces.get(previous)) {
                None => InlineReferenceNeighbor::Boundary,
                Some(InlineRenderPiece::Spans(spans)) => spans_neighbor(spans, true),
                Some(InlineRenderPiece::Reference { .. }) => InlineReferenceNeighbor::Reference,
            };
            let after = match pieces.get(index + 1) {
                None => InlineReferenceNeighbor::Boundary,
                Some(InlineRenderPiece::Spans(spans)) => spans_neighbor(spans, false),
                Some(InlineRenderPiece::Reference { .. }) => InlineReferenceNeighbor::Reference,
            };
            (before, after)
        })
        .collect()
}

fn spans_inline_pieces(
    spans: &[InlineSpan],
    snapshot: &SemanticSnapshot,
    context: &MarkdownReferenceContext<'_>,
) -> Vec<InlineRenderPiece> {
    let mut pieces = Vec::new();
    let mut pending: Vec<InlineSpan> = Vec::new();
    for span in spans {
        if span.code || span.link_url.is_some() {
            pending.push(span.clone());
            continue;
        }
        for segment in parse_inline_reference_segments(span.text.as_ref()) {
            match segment {
                InlineReferenceSegment::Text(text) => {
                    if !text.is_empty() {
                        let mut piece = span.clone();
                        piece.text = SharedString::from(text);
                        pending.push(piece);
                    }
                }
                InlineReferenceSegment::Reference(source) => {
                    if !pending.is_empty() {
                        pieces.push(InlineRenderPiece::Spans(std::mem::take(&mut pending)));
                    }
                    let chip = context.chip(&source, snapshot, context.scope);
                    pieces.push(InlineRenderPiece::Reference { source, chip });
                }
            }
        }
    }
    if !pending.is_empty() {
        pieces.push(InlineRenderPiece::Spans(pending));
    }
    pieces
}

#[expect(
    clippy::too_many_arguments,
    reason = "Plain span rendering keeps typography, colour, alignment, selection and context explicit."
)]
fn plain_spans_text(
    id: ElementId,
    spans: &[InlineSpan],
    role: TypographyRole,
    base_color: Hsla,
    bold_override: bool,
    align: TextAlign,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> CachedStyledText {
    let mut text = styled_text_for_spans(
        id,
        spans,
        role,
        base_color,
        bold_override,
        selection,
        cx,
    );
    text.align = align;
    text
}

const INLINE_FLOW_CHIP_LEN: usize = 1;
const INLINE_FLOW_WRAP_ATTEMPTS: usize = 12;

enum InlineFlowItem {
    Text {
        text: SharedString,
        runs: Vec<TextRun>,
    },
    Chip {
        chip_ix: usize,
    },
}

enum InlineFlowMeasureItem {
    Text {
        text: SharedString,
        runs: Vec<TextRun>,
    },
    Chip {
        chip_ix: usize,
        width: Pixels,
        height: Pixels,
        leading_margin: Pixels,
        trailing_margin: Pixels,
    },
}

struct InlineFlowChip {
    element: AnyElement,
    leading_margin: Pixels,
    trailing_margin: Pixels,
    selection_key: SharedString,
    source: SharedString,
    measured_width: Pixels,
    measured_height: Pixels,
}

struct InlineFlowLayout {
    lines: Vec<InlineFlowLine>,
    width: Pixels,
    height: Pixels,
}

struct InlineFlowLine {
    fragments: Vec<InlineFlowFragment>,
    width: Pixels,
    newline_after: bool,
}

enum InlineFlowFragment {
    Text {
        item_ix: usize,
        byte_start: usize,
        x: Pixels,
        width: Pixels,
        text: SharedString,
        lines: Arc<Vec<WrappedLine>>,
    },
    Chip {
        chip_ix: usize,
        x: Pixels,
        width: Pixels,
        height: Pixels,
        leading_margin: Pixels,
    },
}

struct InlineFlowLayoutInput<'a> {
    items: &'a [InlineFlowMeasureItem],
    wrap_width: Pixels,
    wrap_font: &'a Font,
    font_size: Pixels,
    line_height: Pixels,
}

struct InlineFlowTextFragment {
    segment_key: SharedString,
    bounds: Bounds<Pixels>,
    lines: Arc<Vec<WrappedLine>>,
    hitbox: Option<Hitbox>,
}

struct InlineFlowPrepaintState {
    layout_ready: bool,
    text_fragments: Vec<InlineFlowTextFragment>,
}

struct InlineFlowLayoutState {
    layout: Rc<RefCell<Option<Arc<InlineFlowLayout>>>>,
    line_height: Pixels,
}

struct InlineReferenceFlow {
    id: ElementId,
    align: TextAlign,
    line_height: Pixels,
    font_size: Pixels,
    wrap_font: Font,
    items: Vec<InlineFlowItem>,
    chips: Vec<InlineFlowChip>,
    selection: Option<ChatTextSelectionHandle>,
    block: SharedString,
}

fn inline_flow_item_len(item: &InlineFlowMeasureItem) -> usize {
    match item {
        InlineFlowMeasureItem::Text { text, .. } => text.len(),
        InlineFlowMeasureItem::Chip { .. } => INLINE_FLOW_CHIP_LEN,
    }
}

fn inline_flow_chip_width(
    width: Pixels,
    leading_margin: Pixels,
    trailing_margin: Pixels,
    wrap_width: Pixels,
) -> Pixels {
    let available = (wrap_width - leading_margin - trailing_margin).max(Pixels::ZERO);
    width.min(available)
}

fn slice_text_runs(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    let mut sliced = Vec::new();
    let mut cursor = 0usize;
    for run in runs {
        let run_end = cursor.saturating_add(run.len);
        let overlap_start = start.max(cursor);
        let overlap_end = end.min(run_end);
        if overlap_end > overlap_start {
            let mut overlap = run.clone();
            overlap.len = overlap_end - overlap_start;
            sliced.push(overlap);
        }
        cursor = run_end;
        if cursor >= end {
            break;
        }
    }
    sliced
}

fn wrap_inline_flow_hard_line(
    input: &InlineFlowLayoutInput<'_>,
    starts: &[usize],
    hard_line: &Range<usize>,
    trailing_newline: bool,
    cx: &App,
    window: &mut Window,
) -> Vec<InlineFlowLine> {
    let mut wrap_fragments = Vec::new();
    for (item_ix, item) in input.items.iter().enumerate() {
        let Some(&item_start) = starts.get(item_ix) else {
            continue;
        };
        let Some(&item_end) = starts.get(item_ix + 1) else {
            continue;
        };
        if item_end <= hard_line.start || item_start >= hard_line.end {
            continue;
        }
        match item {
            InlineFlowMeasureItem::Text { text, .. } => {
                let local_start = hard_line.start.max(item_start) - item_start;
                let local_end = hard_line.end.min(item_end) - item_start;
                if local_start < local_end
                    && let Some(slice) = text.get(local_start..local_end)
                    && !slice.is_empty()
                {
                    wrap_fragments.push(LineFragment::text(slice));
                }
            }
            InlineFlowMeasureItem::Chip {
                width,
                leading_margin,
                trailing_margin,
                ..
            } => {
                if hard_line.start <= item_start && item_end <= hard_line.end {
                    let effective_width = inline_flow_chip_width(
                        *width,
                        *leading_margin,
                        *trailing_margin,
                        input.wrap_width,
                    );
                    wrap_fragments.push(LineFragment::element(
                        *leading_margin + effective_width + *trailing_margin,
                        INLINE_FLOW_CHIP_LEN,
                    ));
                }
            }
        }
    }
    let mut budget = input.wrap_width;
    let mut step = px(0.5);
    let mut previous_width: Option<Pixels> = None;
    let mut lines = Vec::new();
    for _attempt in 0..INLINE_FLOW_WRAP_ATTEMPTS {
        let mut wrapper = cx
            .text_system()
            .line_wrapper(input.wrap_font.clone(), input.font_size);
        let mut line_ranges = Vec::new();
        let mut start = hard_line.start;
        for boundary in wrapper.wrap_line(&wrap_fragments, budget, IndentAdjustment::NoIndent) {
            let end = hard_line
                .start
                .saturating_add(boundary.ix)
                .min(hard_line.end);
            if end > start {
                line_ranges.push(start..end);
                start = end;
            }
            if start >= hard_line.end {
                break;
            }
        }
        if start < hard_line.end || line_ranges.is_empty() {
            line_ranges.push(start..hard_line.end);
        }
        let line_count = line_ranges.len();
        let mut built_lines = Vec::with_capacity(line_count);
        let mut max_width = Pixels::ZERO;
        let mut item_cursor = 0usize;
        for line_range in &line_ranges {
            let mut fragments = Vec::new();
            let mut x = Pixels::ZERO;
            while let Some(&item_end) = starts.get(item_cursor + 1) {
                if item_end <= line_range.start {
                    item_cursor += 1;
                } else {
                    break;
                }
            }
            for item_ix in item_cursor..input.items.len() {
                let Some(&item_start) = starts.get(item_ix) else {
                    break;
                };
                let Some(&item_end) = starts.get(item_ix + 1) else {
                    break;
                };
                if item_start >= line_range.end {
                    break;
                }
                let Some(item) = input.items.get(item_ix) else {
                    break;
                };
                match item {
                    InlineFlowMeasureItem::Text { text, runs } => {
                        let local_start = line_range.start.max(item_start) - item_start;
                        let local_end = line_range.end.min(item_end) - item_start;
                        if local_start < local_end
                            && let Some(slice) = text.get(local_start..local_end)
                        {
                            let subtext = SharedString::from(slice.to_owned());
                            let sub_runs = slice_text_runs(runs, local_start, local_end);
                            let shaped = match window.text_system().shape_text(
                                subtext.clone(),
                                input.font_size,
                                &sub_runs,
                                None,
                                None,
                            ) {
                                Ok(shaped) => shaped.into_vec(),
                                Err(error) => {
                                    logging::warn!(
                                        reason = ?error,
                                        "failed to lay out inline reference text"
                                    );
                                    Vec::new()
                                }
                            };
                            let width = shaped
                                .iter()
                                .map(|line| line.size(input.line_height).width)
                                .fold(Pixels::ZERO, |width, line_width| {
                                    width.max(line_width)
                                });
                            fragments.push(InlineFlowFragment::Text {
                                item_ix,
                                byte_start: local_start,
                                x,
                                width,
                                text: subtext,
                                lines: Arc::new(shaped),
                            });
                            x += width;
                        }
                    }
                    InlineFlowMeasureItem::Chip {
                        chip_ix,
                        width,
                        height,
                        leading_margin,
                        trailing_margin,
                    } => {
                        if line_range.start <= item_start && item_end <= line_range.end {
                            let effective_width = inline_flow_chip_width(
                                *width,
                                *leading_margin,
                                *trailing_margin,
                                input.wrap_width,
                            );
                            let advance = *leading_margin + effective_width + *trailing_margin;
                            fragments.push(InlineFlowFragment::Chip {
                                chip_ix: *chip_ix,
                                x,
                                width: effective_width,
                                height: *height,
                                leading_margin: *leading_margin,
                            });
                            x += advance;
                        }
                    }
                }
            }
            max_width = max_width.max(x);
            built_lines.push(InlineFlowLine {
                fragments,
                width: x,
                newline_after: false,
            });
        }
        if let Some(last) = built_lines.last_mut() {
            last.newline_after = trailing_newline;
        }
        let overflow = max_width - input.wrap_width;
        lines = built_lines;
        if overflow <= Pixels::ZERO || budget <= px(0.5) {
            break;
        }
        if previous_width.is_none_or(|previous| max_width < previous) {
            step = overflow.max(px(0.5));
        } else {
            step = (step * 2.0).max(px(0.5));
        }
        previous_width = Some(max_width);
        let next_budget = (budget - step).max(px(0.5));
        if next_budget >= budget {
            break;
        }
        budget = next_budget;
    }
    lines
}

fn layout_inline_flow(
    input: &InlineFlowLayoutInput<'_>,
    cx: &App,
    window: &mut Window,
) -> InlineFlowLayout {
    let mut starts = Vec::with_capacity(input.items.len() + 1);
    let mut offset = 0usize;
    starts.push(0);
    for item in input.items {
        offset = offset.saturating_add(inline_flow_item_len(item));
        starts.push(offset);
    }
    let total_len = offset;
    let mut hard_lines = Vec::new();
    let mut line_start = 0usize;
    for (item_ix, item) in input.items.iter().enumerate() {
        if let InlineFlowMeasureItem::Text { text, .. } = item {
            let item_start = starts.get(item_ix).copied().unwrap_or_default();
            for (newline_ix, _) in text.match_indices('\n') {
                let newline = item_start.saturating_add(newline_ix);
                hard_lines.push(line_start..newline);
                line_start = newline.saturating_add(1);
            }
        }
    }
    hard_lines.push(line_start..total_len);
    let mut lines = Vec::new();
    for hard_line in hard_lines {
        let newline_after = hard_line.end < total_len;
        if hard_line.is_empty() {
            lines.push(InlineFlowLine {
                fragments: Vec::new(),
                width: Pixels::ZERO,
                newline_after,
            });
            continue;
        }
        lines.extend(wrap_inline_flow_hard_line(
            input,
            &starts,
            &hard_line,
            newline_after,
            cx,
            window,
        ));
    }
    let height = input.line_height * lines.len().max(1) as f32;
    InlineFlowLayout {
        lines,
        width: input.wrap_width,
        height,
    }
}

impl Element for InlineReferenceFlow {
    type RequestLayoutState = InlineFlowLayoutState;
    type PrepaintState = InlineFlowPrepaintState;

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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut line_height = self.line_height;
        for chip in &mut self.chips {
            let measured = chip.element.layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            );
            chip.measured_width = measured.width;
            chip.measured_height = measured.height;
            line_height = line_height.max(measured.height);
        }
        let measure_items = self
            .items
            .iter()
            .map(|item| match item {
                InlineFlowItem::Text { text, runs } => InlineFlowMeasureItem::Text {
                    text: text.clone(),
                    runs: runs.clone(),
                },
                InlineFlowItem::Chip { chip_ix } => {
                    let chip = self.chips.get(*chip_ix);
                    InlineFlowMeasureItem::Chip {
                        chip_ix: *chip_ix,
                        width: chip.map_or(Pixels::ZERO, |chip| chip.measured_width),
                        height: chip.map_or(Pixels::ZERO, |chip| chip.measured_height),
                        leading_margin: chip.map_or(Pixels::ZERO, |chip| chip.leading_margin),
                        trailing_margin: chip.map_or(Pixels::ZERO, |chip| chip.trailing_margin),
                    }
                }
            })
            .collect::<Vec<_>>();
        let wrap_font = self.wrap_font.clone();
        let font_size = self.font_size;
        let shared_layout = Rc::new(RefCell::new(None));
        let current_layout = shared_layout.clone();
        let layout_id = window.request_measured_layout(Style::default(), {
            move |known_dimensions, available_space, window, cx| {
                let wrap_width = known_dimensions
                    .width
                    .or(match available_space.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    })
                    .unwrap_or_else(|| px(640.0))
                    .max(px(1.0));
                let input = InlineFlowLayoutInput {
                    items: &measure_items,
                    wrap_width,
                    wrap_font: &wrap_font,
                    font_size,
                    line_height,
                };
                let layout = Arc::new(layout_inline_flow(&input, cx, window));
                let measured = size(layout.width, layout.height);
                *current_layout.borrow_mut() = Some(layout);
                measured
            }
        });
        (
            layout_id,
            InlineFlowLayoutState {
                layout: shared_layout,
                line_height,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let layout = request_layout.layout.borrow().as_ref().cloned();
        let Some(layout) = layout else {
            return InlineFlowPrepaintState {
                layout_ready: false,
                text_fragments: Vec::new(),
            };
        };
        let line_height = request_layout.line_height;
        let align = self.align;
        let selection = self.selection.as_ref();
        let block = &self.block;
        let chips = &mut self.chips;
        let mut text_fragments = Vec::new();
        for (line_ix, line) in layout.lines.iter().enumerate() {
            let line_top = bounds.origin.y + line_height * line_ix as f32;
            let line_x = bounds.origin.x
                + aligned_subline_offset(align, bounds.size.width, Pixels::ZERO, line.width);
            for fragment in &line.fragments {
                match fragment {
                    InlineFlowFragment::Text {
                        item_ix,
                        byte_start,
                        x,
                        width,
                        text,
                        lines,
                    } => {
                        let fragment_origin = point(line_x + *x, line_top);
                        let fragment_bounds = Bounds::new(fragment_origin, size(*width, line_height));
                        let segment_key =
                            SharedString::from(format!("{block}-text-{item_ix}-{byte_start}"));
                        if let Some(selection) = selection {
                            selection.register_segment(
                                ChatTextSegment::new(
                                    segment_key.clone(),
                                    text.clone(),
                                    fragment_bounds,
                                    lines.clone(),
                                    line_height,
                                    TextAlign::Left,
                                )
                                .in_block(block.clone()),
                            );
                        }
                        let hitbox = selection
                            .map(|_| window.insert_hitbox(fragment_bounds, HitboxBehavior::Normal));
                        text_fragments.push(InlineFlowTextFragment {
                            segment_key,
                            bounds: fragment_bounds,
                            lines: lines.clone(),
                            hitbox,
                        });
                    }
                    InlineFlowFragment::Chip {
                        chip_ix,
                        x,
                        width,
                        height,
                        leading_margin,
                    } => {
                        let Some(chip) = chips.get_mut(*chip_ix) else {
                            continue;
                        };
                        let chip_origin = point(
                            line_x + *x + *leading_margin,
                            line_top + (line_height - *height) / 2.,
                        );
                        let chip_bounds = Bounds::new(chip_origin, size(*width, *height));
                        if let Some(selection) = selection {
                            selection.register_segment(
                                ChatTextSegment::inline_text(
                                    chip.selection_key.clone(),
                                    chip.source.clone(),
                                    chip_bounds,
                                    line_height,
                                )
                                .in_block(block.clone()),
                            );
                        }
                        let _focus = chip.element.prepaint_as_root(
                            chip_origin,
                            size(
                                AvailableSpace::Definite(*width),
                                AvailableSpace::Definite(*height),
                            ),
                            window,
                            cx,
                        );
                    }
                }
            }
            if line.newline_after
                && let Some(selection) = selection
            {
                let newline_key = SharedString::from(format!("{block}-newline-{line_ix}"));
                let newline_bounds = Bounds::new(
                    point(line_x + line.width, line_top),
                    size(Pixels::ZERO, line_height),
                );
                selection.register_segment(
                    ChatTextSegment::new(
                        newline_key,
                        SharedString::from("\n"),
                        newline_bounds,
                        Arc::new(Vec::new()),
                        line_height,
                        TextAlign::Left,
                    )
                    .in_block(block.clone()),
                );
            }
        }
        InlineFlowPrepaintState {
            layout_ready: true,
            text_fragments,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_height = request_layout.line_height;
        for fragment in &prepaint.text_fragments {
            for wrapped_line in fragment.lines.iter() {
                if let Err(error) = wrapped_line.paint_background(
                    fragment.bounds.origin,
                    line_height,
                    TextAlign::Left,
                    Some(fragment.bounds),
                    window,
                    cx,
                ) {
                    logging::trace!(reason = ?error, "inline reference text background skipped");
                }
            }
        }
        if let Some(selection) = self.selection.as_ref() {
            let color = cx.global::<AppTheme>().colors.accent.subtle;
            for fragment in &prepaint.text_fragments {
                if let Some(range) = selection.selection_range_for(fragment.segment_key.as_ref()) {
                    for rect in selection_rects_for_lines(
                        fragment.bounds,
                        fragment.lines.as_slice(),
                        line_height,
                        TextAlign::Left,
                        range,
                    ) {
                        window.paint_quad(fill(rect, color));
                    }
                }
            }
            for fragment in &prepaint.text_fragments {
                let Some(hitbox) = fragment.hitbox.as_ref() else {
                    continue;
                };
                window.set_cursor_style(CursorStyle::IBeam, hitbox);
                let event_selection = selection.clone();
                let event_hitbox = hitbox.clone();
                let event_key = fragment.segment_key.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.button != MouseButton::Left
                        || !event_hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let Some(offset) =
                        event_selection.segment_offset(event_key.as_ref(), event.position)
                    else {
                        return;
                    };
                    event_selection.focus(window, cx);
                    event_selection.press(
                        event_key.as_ref(),
                        offset,
                        event.click_count,
                        event.modifiers.shift,
                    );
                    window.refresh();
                });
            }
        }
        for fragment in &prepaint.text_fragments {
            for wrapped_line in fragment.lines.iter() {
                if let Err(error) = wrapped_line.paint(
                    fragment.bounds.origin,
                    line_height,
                    TextAlign::Left,
                    Some(fragment.bounds),
                    window,
                    cx,
                ) {
                    logging::trace!(reason = ?error, "inline reference text paint skipped");
                }
            }
        }
        if prepaint.layout_ready {
            for chip in &mut self.chips {
                chip.element.paint(window, cx);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Inline reference rendering keeps typography, colour, alignment, selection, references and context explicit."
)]
fn render_inline_spans(
    id: ElementId,
    spans: &[InlineSpan],
    role: TypographyRole,
    base_color: Hsla,
    bold_override: bool,
    align: TextAlign,
    selection: Option<&ChatTextSelectionHandle>,
    references: Option<&MarkdownReferenceContext<'_>>,
    cx: &App,
) -> AnyElement {
    let Some(context) = references else {
        return plain_spans_text(
            id,
            spans,
            role,
            base_color,
            bold_override,
            align,
            selection,
            cx,
        )
        .into_any_element();
    };
    let Some(snapshot) = context.snapshot else {
        return plain_spans_text(
            id,
            spans,
            role,
            base_color,
            bold_override,
            align,
            selection,
            cx,
        )
        .into_any_element();
    };
    let pieces = spans_inline_pieces(spans, snapshot, context);
    if !pieces
        .iter()
        .any(|piece| matches!(piece, InlineRenderPiece::Reference { .. }))
    {
        return plain_spans_text(
            id,
            spans,
            role,
            base_color,
            bold_override,
            align,
            selection,
            cx,
        )
        .into_any_element();
    }
    let theme = cx.global::<AppTheme>();
    let block_key = SharedString::from(id.to_string());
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
    let wrap_font = Font {
        weight: if bold_override {
            FontWeight::SEMIBOLD
        } else {
            base_font.weight
        },
        ..base_font.clone()
    };
    let font_size = scaled(metrics.size, cx);
    let line_height = scaled(metrics.line_height, cx);
    let neighbors = inline_piece_neighbors(&pieces);
    let mut items = Vec::new();
    let mut chips = Vec::new();
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    for (piece_position, piece) in pieces.into_iter().enumerate() {
        match piece {
            InlineRenderPiece::Spans(text_spans) => {
                let (text, runs) = build_spans_runs(
                    &text_spans,
                    &base_font,
                    &mono_font,
                    base_color,
                    bold_override,
                    cx,
                );
                if !text.is_empty() {
                    items.push(InlineFlowItem::Text { text, runs });
                }
            }
            InlineRenderPiece::Reference { source, chip } => {
                let address = chip.address().to_owned();
                let occurrence = occurrences.entry(address.clone()).or_default();
                *occurrence += 1;
                let identifier = if *occurrence == 1 {
                    format!("{block_key}-{address}")
                } else {
                    format!("{block_key}-{address}-{occurrence}")
                };
                let chip_id = ElementId::Name(SharedString::from(identifier.clone()));
                let chip_selection_key =
                    SharedString::from(format!("{identifier}-selection"));
                let chip_source = SharedString::from(source);
                let (before, after) = neighbors.get(piece_position).copied().unwrap_or((
                    InlineReferenceNeighbor::Boundary,
                    InlineReferenceNeighbor::Boundary,
                ));
                let leading_margin = inline_reference_leading_margin(before, cx);
                let trailing_margin = inline_reference_trailing_margin(after, cx);
                let chip_ix = chips.len();
                chips.push(InlineFlowChip {
                    element: chip.into_chip_element(chip_id, context.on_click.clone(), true),
                    leading_margin,
                    trailing_margin,
                    selection_key: chip_selection_key,
                    source: chip_source,
                    measured_width: Pixels::ZERO,
                    measured_height: Pixels::ZERO,
                });
                items.push(InlineFlowItem::Chip { chip_ix });
            }
        }
    }
    InlineReferenceFlow {
        id,
        align,
        line_height,
        font_size,
        wrap_font,
        items,
        chips,
        selection: selection.cloned(),
        block: block_key,
    }
    .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkdownFlow {
    Paragraph,
    Label,
    List,
    Heading,
    Code,
    Other,
}

fn markdown_flow(block: &MarkdownBlock) -> MarkdownFlow {
    match block {
        MarkdownBlock::Paragraph { spans }
            if spans.len() == 1
                && spans[0].bold
                && !spans[0].text.trim().is_empty()
                && !spans[0].text.contains('\n') =>
        {
            MarkdownFlow::Label
        }
        MarkdownBlock::Paragraph { .. } | MarkdownBlock::Blockquote { .. } => {
            MarkdownFlow::Paragraph
        }
        MarkdownBlock::Heading { .. } => MarkdownFlow::Heading,
        MarkdownBlock::BulletItem { .. } | MarkdownBlock::OrderedItem { .. } => {
            MarkdownFlow::List
        }
        MarkdownBlock::CodeBlock { .. } => MarkdownFlow::Code,
        MarkdownBlock::HorizontalRule | MarkdownBlock::Table { .. } => MarkdownFlow::Other,
    }
}

fn markdown_flow_gap(theme: &AppTheme, previous: MarkdownFlow, current: MarkdownFlow) -> Pixels {
    let space = &theme.style.space;
    match (previous, current) {
        (MarkdownFlow::List, MarkdownFlow::List) => space.field_detail_gap,
        (MarkdownFlow::Label, _) | (MarkdownFlow::Heading, _) => space.field_detail_gap,
        (_, MarkdownFlow::Label) | (_, MarkdownFlow::Heading) => space.field_gap,
        (MarkdownFlow::List, _) => space.field_gap,
        _ => space.control_gap,
    }
}

fn markdown_block_spacing(
    previous: &mut Option<MarkdownFlow>,
    block: &MarkdownBlock,
    theme: &AppTheme,
) -> Pixels {
    let current = markdown_flow(block);
    let spacing = previous.map_or(Pixels::ZERO, |previous| {
        markdown_flow_gap(theme, previous, current)
    });
    *previous = Some(current);
    spacing
}

fn markdown_block_slot(spacing: Pixels, child: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .pt(spacing)
        .child(child)
        .into_any_element()
}

pub fn render_markdown_block(
    id: ElementId,
    source: &Arc<str>,
    muted: bool,
    cx: &App,
) -> AnyElement {
    render_markdown_block_with_selection(id, source, muted, None, cx)
}

pub fn render_markdown_block_with_selection(
    id: ElementId,
    source: &Arc<str>,
    muted: bool,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    render_markdown_block_with_references(id, source, muted, selection, None, cx)
}

pub(crate) fn render_markdown_block_with_references(
    id: ElementId,
    source: &Arc<str>,
    muted: bool,
    selection: Option<&ChatTextSelectionHandle>,
    references: Option<&MarkdownReferenceContext<'_>>,
    cx: &App,
) -> AnyElement {
    let blocks = parse_markdown_blocks_cached(source);
    let parent_key = id.to_string();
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

    let mut container = v_flex().id(id).w_full().min_w_0();
    let mut previous_flow: Option<MarkdownFlow> = None;
    for (block_index, block) in blocks.iter().enumerate() {
        let sub_id = ElementId::Name(SharedString::from(format!("{parent_key}-md-{block_index}")));
        let top_gap = markdown_block_spacing(&mut previous_flow, block, theme);
        match block {
            MarkdownBlock::Heading { level, spans } => {
                let role = match level {
                    1 | 2 => TypographyRole::SectionTitle,
                    3 => TypographyRole::PanelTitle,
                    _ => TypographyRole::Body,
                };
                container = container.child(markdown_block_slot(
                    top_gap,
                    div().w_full().min_w_0().child(render_inline_spans(
                        sub_id,
                        spans,
                        role,
                        base_color,
                        true,
                        TextAlign::Left,
                        selection,
                        references,
                        cx,
                    )),
                ));
            }
            MarkdownBlock::Paragraph { spans } => {
                container = container.child(markdown_block_slot(
                    top_gap,
                    div().w_full().min_w_0().child(render_inline_spans(
                        sub_id,
                        spans,
                        TypographyRole::Body,
                        base_color,
                        false,
                        TextAlign::Left,
                        selection,
                        references,
                        cx,
                    )),
                ));
            }
            MarkdownBlock::BulletItem { indent, spans } => {
                let indent_px = panel_padding * f32::from(*indent);
                container = container.child(markdown_block_slot(
                    top_gap,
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
                        .child(div().flex_1().min_w_0().child(render_inline_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            base_color,
                            false,
                            TextAlign::Left,
                            selection,
                            references,
                            cx,
                        ))),
                ));
            }
            MarkdownBlock::OrderedItem {
                indent,
                number,
                spans,
            } => {
                let indent_px = panel_padding * f32::from(*indent);
                container = container.child(markdown_block_slot(
                    top_gap,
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
                        .child(div().flex_1().min_w_0().child(render_inline_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            base_color,
                            false,
                            TextAlign::Left,
                            selection,
                            references,
                            cx,
                        ))),
                ));
            }
            MarkdownBlock::Blockquote { spans } => {
                container = container.child(markdown_block_slot(
                    top_gap,
                    div()
                        .w_full()
                        .min_w_0()
                        .border_l_2()
                        .border_color(border_default)
                        .pl(padding_x)
                        .child(render_inline_spans(
                            sub_id,
                            spans,
                            TypographyRole::Body,
                            text_secondary,
                            false,
                            TextAlign::Left,
                            selection,
                            references,
                            cx,
                        )),
                ));
            }
            MarkdownBlock::HorizontalRule => {
                container = container.child(markdown_block_slot(
                    top_gap,
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(border_subtle)
                        .my(gap / 2.0),
                ));
            }
            MarkdownBlock::CodeBlock { lang, code } => {
                let copy_payload = code.clone();
                let copy_id = ElementId::Name(SharedString::from(format!(
                    "{parent_key}-md-copy-{block_index}"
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
                let code_element = match selection {
                    Some(selection) => code_element.with_selection(selection),
                    None => code_element,
                };
                container = container.child(markdown_block_slot(
                    top_gap,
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
                                        typography(div(), TypographyRole::Metadata, size_token, cx)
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
                                    .with_size(Size::Small)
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
                ));
            }
            MarkdownBlock::Table {
                headers,
                alignments,
                rows,
            } => {
                let mut table_box = v_flex()
                    .w_full()
                    .min_w_0()
                    .rounded(radius_md)
                    .border_1()
                    .border_color(border_subtle)
                    .overflow_hidden();
                for (row_index, cells) in std::iter::once(headers).chain(rows).enumerate() {
                    let header = row_index == 0;
                    let (role, color) = if header {
                        (TypographyRole::Metadata, text_primary)
                    } else {
                        (TypographyRole::Body, base_color)
                    };
                    let mut row = h_flex()
                        .w_full()
                        .when(header, |row| row.bg(surface_sunken))
                        .when(!header, |row| row.border_t_1().border_color(border_subtle))
                        .px(padding_x)
                        .py(gap / 2.0)
                        .gap(gap);
                    for (column_index, spans) in cells.iter().enumerate() {
                        let cell_id = ElementId::Name(SharedString::from(format!(
                            "{parent_key}-md-cell-{block_index}-{row_index}-{column_index}"
                        )));
                        let align = alignments.get(column_index).copied().unwrap_or_default();
                        let text = render_inline_spans(
                            cell_id,
                            spans,
                            role,
                            color,
                            header,
                            align,
                            selection,
                            references,
                            cx,
                        );
                        row = row.child(div().flex_1().min_w_0().overflow_hidden().child(text));
                    }
                    table_box = table_box.child(row);
                }
                container = container.child(markdown_block_slot(top_gap, table_box));
            }
        }
    }

    container.into_any_element()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::base::test_support::snapshots;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Bounds, Context, ElementId, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, TextAlign, Window, div, point, px, size,
    };
    use project_model::{
        CreativeDefaults, SemanticSnapshot, SemanticUpdate, SourceFile, SymbolScope, parse_source,
        update_snapshot,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        ChatTextSegment, ChatTextSelection, ChatTextSelectionHandle, MarkdownBlock,
        MarkdownReferenceContext, TextSelectionPoint, parse_inline_spans, parse_markdown_blocks,
        parse_markdown_blocks_cached, render_markdown_block_with_references, word_range_in_text,
    };

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn markdown_reference_snapshot() -> SemanticSnapshot {
        let shared = r#"<image-gen id="shared-shot" name="共用镜头">
  <params provider="studio" model="image-preview" />
  <prompt>共用镜头</prompt>
</image-gen>
"#;
        let linxiao = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
  </variant>
</entity>
"#;
        let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
        for (path, text) in [
            ("entities/linxiao.xml", linxiao),
            ("canvases/a/nodes/shared-shot.xml", shared),
            ("canvases/b/nodes/shared-shot.xml", shared),
        ] {
            update = update.with_file(parse_source(
                SourceFile::new(
                    path.to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(text.as_bytes()),
                ),
                None,
            ));
        }
        update_snapshot(None, update)
    }

    fn selection_segment(key: &str, text: &str) -> ChatTextSegment {
        ChatTextSegment::new(
            key.to_owned(),
            text.to_owned(),
            Bounds::new(point(px(0.), px(0.)), size(px(200.), px(16.))),
            Arc::new(Vec::new()),
            px(16.),
            TextAlign::Left,
        )
    }

    #[test]
    fn chat_selection_normalizes_ranges_across_segments_and_clears() {
        let mut selection = ChatTextSelection::default();
        selection.begin_frame();
        selection.register_segment(selection_segment("a", "alpha"));
        selection.register_segment(selection_segment("b", "beta gamma"));
        assert_eq!(selection.selected_text(), "");
        assert_eq!(selection.selection_range_for("a"), None);

        selection.set_selection(
            TextSelectionPoint::new("a", 1),
            TextSelectionPoint::new("a", 4),
            false,
        );
        assert_eq!(selection.selection_range_for("a"), Some(1..4));
        assert_eq!(selection.selected_text(), "lph");

        selection.set_selection(
            TextSelectionPoint::new("b", 8),
            TextSelectionPoint::new("a", 2),
            true,
        );
        assert_eq!(selection.selection_range_for("a"), Some(2..5));
        assert_eq!(selection.selection_range_for("b"), Some(0..8));
        assert_eq!(selection.selected_text(), "pha\nbeta gam");

        selection.clear();
        assert_eq!(selection.selected_text(), "");
        assert_eq!(selection.selection_range_for("a"), None);
        assert!(!selection.has_non_empty_selection());
    }

    #[test]
    fn chat_selection_clamps_offsets_to_character_boundaries() {
        let mut selection = ChatTextSelection::default();
        selection.begin_frame();
        selection.register_segment(selection_segment("utf8", "aé中"));
        selection.set_selection(
            TextSelectionPoint::new("utf8", 0),
            TextSelectionPoint::new("utf8", 2),
            false,
        );
        assert_eq!(selection.selection_range_for("utf8"), Some(0..1));
        assert_eq!(selection.selected_text(), "a");
        selection.set_selection(
            TextSelectionPoint::new("utf8", 1),
            TextSelectionPoint::new("utf8", 3),
            false,
        );
        assert_eq!(selection.selected_text(), "é");
    }

    #[test]
    fn double_click_word_boundaries_cover_ascii_underscores_and_cjk() {
        assert_eq!(word_range_in_text("hello_world again", 3), 0..11);
        assert_eq!(word_range_in_text("hello_world again", 14), 12..17);
        assert_eq!(word_range_in_text("你好，世界！", 1), 0..6);
        assert_eq!(word_range_in_text("你好，世界！", 10), 9..15);
        assert_eq!(word_range_in_text("你好，世界！", 7), 6..9);
        assert_eq!(word_range_in_text("", 4), 0..0);
    }

    #[test]
    fn parses_rich_markdown_blocks_accurately() {
        let sample = "# Heading\n\nParagraph with **bold**, *italic*, `code`, ~~del~~, and [link](https://example.com).\n\n- bullet one\n1. ordered one\n\n> quoted line\n\n---\n\n```rust\nfn main() {}\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        let blocks = parse_markdown_blocks(sample);
        assert!(matches!(
            blocks.first(),
            Some(MarkdownBlock::Heading { level: 1, .. })
        ));
        assert!(blocks.iter().any(|block| matches!(block, MarkdownBlock::CodeBlock { lang: Some(lang), .. } if lang.as_ref() == "rust")));
        assert!(blocks.iter().any(|block| matches!(block, MarkdownBlock::Table { headers, rows, .. } if headers.len() == 2 && rows.len() == 1)));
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
    fn cached_runs_distinguish_decoration_changes() {
        let mut run = super::TextRun {
            len: 1,
            underline: Some(super::UnderlineStyle::default()),
            ..Default::default()
        };
        let key = super::hash_runs(std::slice::from_ref(&run));
        run.underline = Some(super::UnderlineStyle {
            wavy: true,
            ..Default::default()
        });
        assert_ne!(key, super::hash_runs(&[run]));
    }

    #[test]
    fn table_uses_header_columns_and_preserves_escaped_pipes() {
        let blocks = parse_markdown_blocks("| A | B |\n| :---: | ---: |\n| x\\|y |\n");
        assert!(matches!(
            blocks.as_slice(),
            [MarkdownBlock::Table { alignments, rows, .. }]
                if alignments.as_slice() == [super::TextAlign::Center, super::TextAlign::Right]
                    && rows[0].len() == 2
                    && rows[0][0][0].text.as_ref() == "x|y"
                    && rows[0][1].is_empty()
        ));
    }

    #[test]
    fn renders_escaped_reference_names_without_formatting() {
        let spans = parse_inline_spans(r"A\<主角\> \& B\-\*test\*");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text.as_ref(), "A<主角> & B-*test*");
    }

    #[test]
    fn fences_require_the_opening_character_and_length() {
        for marker in ["````", "~~~"] {
            let blocks = parse_markdown_blocks(&format!("{marker}md\n```\nabc\n{marker}\nnext"));
            assert!(matches!(
                blocks.as_slice(),
                [MarkdownBlock::CodeBlock { code, .. }, MarkdownBlock::Paragraph { .. }]
                    if code.as_ref() == "```\nabc"
            ));
        }
    }

    #[test]
    fn parsed_markdown_cache_returns_shared_arc_on_hit() {
        let source: Arc<str> = Arc::from("## Title\n\nHello **world**");
        let first = parse_markdown_blocks_cached(&source);
        let second = parse_markdown_blocks_cached(&source);
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn bracketed_prefix_does_not_swallow_following_markdown_link() {
        let spans = parse_inline_spans("[Step 1] Read [the docs](https://example.com)");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].text.as_ref(), "[Step 1] Read ");
        assert_eq!(spans[0].link_url, None);
        assert_eq!(spans[1].text.as_ref(), "the docs");
        assert_eq!(
            spans[1].link_url.as_ref().map(|url| url.as_ref()),
            Some("https://example.com")
        );
    }
    #[test]
    fn inline_reference_selection_keeps_source_text_without_line_breaks() {
        let mut selection = ChatTextSelection::default();
        selection.begin_frame();
        selection.register_segment(selection_segment("prefix", "已核对 ").in_block("paragraph"));
        selection.register_segment(
            ChatTextSegment::inline_text(
                "chip",
                "@{ep01-shot02#at=95%}",
                Bounds::new(point(px(200.), px(0.)), size(px(120.), px(16.))),
                px(16.),
            )
            .in_block("paragraph"),
        );
        selection.register_segment(selection_segment("suffix", " 的画面").in_block("paragraph"));
        selection.set_selection(
            TextSelectionPoint::new("prefix", 0),
            TextSelectionPoint::new("suffix", " 的画面".len()),
            false,
        );
        assert_eq!(
            selection.selected_text(),
            "已核对 @{ep01-shot02#at=95%} 的画面"
        );
    }

    #[gpui_kit::test]
    fn inline_references_render_states_and_leave_code_literal(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let snapshot = markdown_reference_snapshot();
        let source: Arc<str> = Arc::from(
            "见 @{linxiao}、@{shared-shot} 与 @{missing-shot}。\n\n```\n@{linxiao}\n```\n\n`@{linxiao}`",
        );
        let (_, window) = cx.add_window_view(move |_, _| InlineReplyView {
            source,
            snapshot,
            scope: SymbolScope::Global,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let labels = window.update(|window, _| {
            snapshots(window)
                .into_iter()
                .filter_map(|snapshot| snapshot.label().map(str::to_string))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            labels
                .iter()
                .filter(|label| label.as_str() == "Entity 林霄")
                .count(),
            1,
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|label| label == "shared-shot · Found on several canvases: a, b"),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|label| label == "Invalid reference missing-shot"),
            "{labels:?}"
        );
    }

    #[gpui_kit::test]
    fn inline_reference_partial_stream_stays_plain_until_closing_brace(
        cx: &mut TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let snapshot = markdown_reference_snapshot();
        let (view, window) = cx.add_window_view(move |_, _| InlineReplyView {
            source: Arc::from("见 @{linx"),
            snapshot,
            scope: SymbolScope::Global,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let labels = window.update(|window, _| {
            snapshots(window)
                .into_iter()
                .filter_map(|snapshot| snapshot.label().map(str::to_string))
                .collect::<Vec<_>>()
        });
        assert!(
            !labels.iter().any(|label| label == "Entity 林霄"),
            "{labels:?}"
        );
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.source = Arc::from("见 @{linxiao}");
                cx.notify();
            });
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let labels = window.update(|window, _| {
            snapshots(window)
                .into_iter()
                .filter_map(|snapshot| snapshot.label().map(str::to_string))
                .collect::<Vec<_>>()
        });
        assert!(
            labels.iter().any(|label| label == "Entity 林霄"),
            "{labels:?}"
        );
    }

    #[gpui_kit::test]
    fn inline_reference_flow_keeps_following_text_on_the_chip_line(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let snapshot = markdown_reference_snapshot();
        let selection = ChatTextSelectionHandle::detached();
        let view_selection = selection.clone();
        let source: Arc<str> = Arc::from("2. 中景：@{linxiao} 停在门槛外，左眉尾的浅疤被侧光勾出。");
        let (_, window) = cx.add_window_view(move |_, _| InlineFlowWrapView {
            source,
            snapshot,
            scope: SymbolScope::Global,
            selection: view_selection,
        });
        selection.begin_frame();
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let state = selection.state.borrow();
        let chip = state
            .segments()
            .iter()
            .find(|segment| segment.key().as_ref().contains("linxiao"))
            .expect("inline reference chip segment");
        let text = state
            .segments()
            .iter()
            .find(|segment| segment.text().as_ref().contains("停在"))
            .expect("text segment after the chip");
        assert!(
            text.bounds.top() < chip.bounds.bottom() && text.bounds.bottom() > chip.bounds.top(),
            "text after the chip should share its line: chip {:?}, text {:?}",
            chip.bounds,
            text.bounds
        );
        assert!(
            text.bounds.left() >= chip.bounds.right() - px(1.0),
            "text after the chip should start beside it: chip {:?}, text {:?}",
            chip.bounds,
            text.bounds
        );
    }

    #[gpui_kit::test]
    fn inline_reference_flow_preserves_newlines_when_copying_mixed_text(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let snapshot = markdown_reference_snapshot();
        let selection = ChatTextSelectionHandle::detached();
        let view_selection = selection.clone();
        let source: Arc<str> = Arc::from("> 前 @{linxiao}\n>\n> 后");
        let (_, window) = cx.add_window_view(move |_, _| InlineFlowWrapView {
            source,
            snapshot,
            scope: SymbolScope::Global,
            selection: view_selection,
        });
        selection.begin_frame();
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let (first_key, last_key, last_len) = {
            let state = selection.state.borrow();
            let first = state.segments().first().expect("first text segment");
            let last = state.segments().last().expect("last text segment");
            (
                first.key().as_ref().to_owned(),
                last.key().as_ref().to_owned(),
                last.text().len(),
            )
        };
        selection.press(&first_key, 0, 1, false);
        selection.press(&last_key, last_len, 1, true);
        assert_eq!(selection.selected_text(), "前 @{linxiao}\n\n后");
    }

    struct InlineReplyView {
        source: Arc<str>,
        snapshot: SemanticSnapshot,
        scope: SymbolScope,
    }

    impl Render for InlineReplyView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let context =
                MarkdownReferenceContext::new(Some(&self.snapshot), &self.scope, None);
            div().w(px(480.)).child(render_markdown_block_with_references(
                ElementId::Name("inline-reply".into()),
                &self.source,
                false,
                None,
                Some(&context),
                cx,
            ))
        }
    }

    struct InlineFlowWrapView {
        source: Arc<str>,
        snapshot: SemanticSnapshot,
        scope: SymbolScope,
        selection: ChatTextSelectionHandle,
    }

    impl Render for InlineFlowWrapView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let context =
                MarkdownReferenceContext::new(Some(&self.snapshot), &self.scope, None);
            div().w(px(320.)).child(render_markdown_block_with_references(
                ElementId::Name("inline-flow".into()),
                &self.source,
                false,
                Some(&self.selection),
                Some(&context),
                cx,
            ))
        }
    }

}
