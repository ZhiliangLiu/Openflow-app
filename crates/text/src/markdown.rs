use std::collections::HashMap;
use std::collections::HashSet;
use std::ops::Range;

use pulldown_cmark::Event as MarkdownEvent;
use pulldown_cmark::Options;
use pulldown_cmark::Parser as MarkdownParser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;
use types::ErrorCode;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

pub const MAX_FRONT_MATTER_BYTES: usize = 16 * 1024;

const MAX_YAML_DEPTH: usize = 8;
const BOM_BYTES: usize = 3;
const YAML_FENCE: &str = "---";
const TOML_FENCE: &str = "+++";

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownScan {
    front_matter: Option<FrontMatter>,
    headings: Vec<MarkdownHeading>,
    scannable_ranges: Vec<Range<usize>>,
    errors: Vec<MarkdownError>,
}

impl MarkdownScan {
    pub fn front_matter(&self) -> Option<&FrontMatter> {
        self.front_matter.as_ref()
    }

    pub fn headings(&self) -> &[MarkdownHeading] {
        &self.headings
    }

    pub fn scannable_ranges(&self) -> &[Range<usize>] {
        &self.scannable_ranges
    }

    pub fn errors(&self) -> &[MarkdownError] {
        &self.errors
    }

    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontMatter {
    block_range: Range<usize>,
    content_range: Range<usize>,
    id: FrontMatterText,
    kind: FrontMatterText,
    name: FrontMatterText,
    summary: Option<FrontMatterText>,
    aliases: Vec<FrontMatterText>,
    section_aliases: Vec<SectionAliases>,
}

impl FrontMatter {
    pub fn block_range(&self) -> Range<usize> {
        self.block_range.clone()
    }

    pub fn content_range(&self) -> Range<usize> {
        self.content_range.clone()
    }

    pub fn id(&self) -> &FrontMatterText {
        &self.id
    }

    pub fn kind(&self) -> &FrontMatterText {
        &self.kind
    }

    pub fn name(&self) -> &FrontMatterText {
        &self.name
    }

    pub fn summary(&self) -> Option<&FrontMatterText> {
        self.summary.as_ref()
    }

    pub fn aliases(&self) -> &[FrontMatterText] {
        &self.aliases
    }

    pub fn section_aliases(&self) -> &[SectionAliases] {
        &self.section_aliases
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontMatterText {
    text: String,
    range: Range<usize>,
}

impl FrontMatterText {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SectionAliases {
    section: FrontMatterText,
    aliases: Vec<FrontMatterText>,
}

impl SectionAliases {
    pub fn section(&self) -> &FrontMatterText {
        &self.section
    }

    pub fn aliases(&self) -> &[FrontMatterText] {
        &self.aliases
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownHeading {
    depth: u8,
    range: Range<usize>,
    text_range: Range<usize>,
    section_range: Range<usize>,
    anchor: Option<MarkdownAnchor>,
}

impl MarkdownHeading {
    pub fn depth(&self) -> u8 {
        self.depth
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn text_range(&self) -> Range<usize> {
        self.text_range.clone()
    }

    pub fn section_range(&self) -> Range<usize> {
        self.section_range.clone()
    }

    pub fn anchor(&self) -> Option<&MarkdownAnchor> {
        self.anchor.as_ref()
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownAnchor {
    id: String,
    range: Range<usize>,
    id_range: Range<usize>,
}

impl MarkdownAnchor {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn id_range(&self) -> Range<usize> {
        self.id_range.clone()
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MarkdownError {
    #[error("the front matter is not closed")]
    UnclosedFrontMatter { range: Range<usize> },
    #[error("the front matter exceeds the size limit")]
    FrontMatterTooLarge { range: Range<usize> },
    #[error("the front matter YAML is invalid")]
    InvalidFrontMatterYaml { range: Range<usize> },
    #[error("the front matter is not a mapping")]
    FrontMatterNotMapping { range: Range<usize> },
    #[error("the front matter contains an unknown key")]
    UnknownFrontMatterKey { range: Range<usize> },
    #[error("the front matter contains a duplicate key")]
    DuplicateFrontMatterKey { range: Range<usize> },
    #[error("the front matter is missing a required field")]
    MissingFrontMatterField {
        field: &'static str,
        range: Range<usize>,
    },
    #[error("the front matter value has the wrong shape")]
    InvalidFrontMatterValue { range: Range<usize> },
    #[error("the front matter uses a YAML tag")]
    FrontMatterTag { range: Range<usize> },
    #[error("the front matter uses a YAML anchor")]
    FrontMatterAnchor { range: Range<usize> },
    #[error("the front matter uses a YAML alias")]
    FrontMatterAlias { range: Range<usize> },
    #[error("the front matter has more than one YAML document")]
    MultipleFrontMatterDocuments { range: Range<usize> },
    #[error("the heading anchor is invalid")]
    InvalidAnchor { range: Range<usize> },
    #[error("the heading anchor is duplicated")]
    DuplicateAnchor {
        range: Range<usize>,
        first: Range<usize>,
    },
    #[error("the markdown source could not be parsed")]
    ParseFailed { range: Range<usize> },
}

impl MarkdownError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::UnclosedFrontMatter { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_unclosed")
            }
            Self::FrontMatterTooLarge { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_too_large")
            }
            Self::InvalidFrontMatterYaml { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_invalid_yaml")
            }
            Self::FrontMatterNotMapping { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_not_mapping")
            }
            Self::UnknownFrontMatterKey { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_unknown_key")
            }
            Self::DuplicateFrontMatterKey { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_duplicate_key")
            }
            Self::MissingFrontMatterField { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_missing_field")
            }
            Self::InvalidFrontMatterValue { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_invalid_value")
            }
            Self::FrontMatterTag { .. } => ErrorCode::from_static("text.markdown_front_matter_tag"),
            Self::FrontMatterAnchor { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_anchor")
            }
            Self::FrontMatterAlias { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_alias")
            }
            Self::MultipleFrontMatterDocuments { .. } => {
                ErrorCode::from_static("text.markdown_front_matter_multiple_documents")
            }
            Self::InvalidAnchor { .. } => ErrorCode::from_static("text.markdown_anchor_invalid"),
            Self::DuplicateAnchor { .. } => {
                ErrorCode::from_static("text.markdown_anchor_duplicate")
            }
            Self::ParseFailed { .. } => ErrorCode::from_static("text.markdown_parse_failed"),
        }
    }

    pub fn range(&self) -> Range<usize> {
        match self {
            Self::UnclosedFrontMatter { range }
            | Self::FrontMatterTooLarge { range }
            | Self::InvalidFrontMatterYaml { range }
            | Self::FrontMatterNotMapping { range }
            | Self::UnknownFrontMatterKey { range }
            | Self::DuplicateFrontMatterKey { range }
            | Self::MissingFrontMatterField { range, .. }
            | Self::InvalidFrontMatterValue { range }
            | Self::FrontMatterTag { range }
            | Self::FrontMatterAnchor { range }
            | Self::FrontMatterAlias { range }
            | Self::MultipleFrontMatterDocuments { range }
            | Self::InvalidAnchor { range }
            | Self::DuplicateAnchor { range, .. }
            | Self::ParseFailed { range } => range.clone(),
        }
    }

    pub fn related_range(&self) -> Option<Range<usize>> {
        match self {
            Self::DuplicateAnchor { first, .. } => Some(first.clone()),
            Self::UnclosedFrontMatter { .. }
            | Self::FrontMatterTooLarge { .. }
            | Self::InvalidFrontMatterYaml { .. }
            | Self::FrontMatterNotMapping { .. }
            | Self::UnknownFrontMatterKey { .. }
            | Self::DuplicateFrontMatterKey { .. }
            | Self::MissingFrontMatterField { .. }
            | Self::InvalidFrontMatterValue { .. }
            | Self::FrontMatterTag { .. }
            | Self::FrontMatterAnchor { .. }
            | Self::FrontMatterAlias { .. }
            | Self::MultipleFrontMatterDocuments { .. }
            | Self::InvalidAnchor { .. }
            | Self::ParseFailed { .. } => None,
        }
    }
}

pub fn scan_markdown(source: &str) -> MarkdownScan {
    let mut scan = MarkdownScan::default();
    scan.front_matter = scan_front_matter(source, &mut scan.errors);
    let autolinks = collect_document(source, body_start(source), &mut scan);
    normalize_scannable_ranges(&mut scan.scannable_ranges);
    exclude_ranges(&mut scan.scannable_ranges, &autolinks);
    assign_section_ranges(&mut scan.headings, source.len());
    trim_heading_anchor_ranges(&mut scan.scannable_ranges, &scan.headings);
    report_duplicate_anchors(&scan.headings, &mut scan.errors);
    if !scan.errors.is_empty() {
        logging::debug!(
            errors = scan.errors.len(),
            bytes = source.len(),
            "markdown source scan finished with errors"
        );
    }
    scan
}

fn body_start(source: &str) -> usize {
    [YAML_FENCE, TOML_FENCE]
        .into_iter()
        .find_map(|fence| match front_matter_bounds(source, fence) {
            FrontMatterBounds::Closed { block, .. } => Some(block.end),
            FrontMatterBounds::Absent | FrontMatterBounds::Unclosed { .. } => None,
        })
        .unwrap_or_else(|| bom_length(source))
}

fn collect_document(source: &str, body_start: usize, scan: &mut MarkdownScan) -> Vec<Range<usize>> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let body = source.get(body_start..).unwrap_or_default();
    let mut collector = DocumentCollector::new(source);
    for (event, range) in MarkdownParser::new_ext(body, options).into_offset_iter() {
        collector.collect(event, range.start + body_start..range.end + body_start, scan);
    }
    collector.finish_text(scan);
    collector.autolinks
}

struct OpenHeading {
    depth: u8,
    range: Range<usize>,
    content: Option<Range<usize>>,
}

struct LiteralSegment {
    range: Range<usize>,
    starts_line: bool,
}

struct DocumentCollector<'source> {
    source: &'source str,
    text: Option<Range<usize>>,
    segment: Option<LiteralSegment>,
    starts_line: bool,
    heading: Option<OpenHeading>,
    cell_end: Option<usize>,
    skipped_depth: usize,
    link_depth: usize,
    container_depth: usize,
    rejected_until: usize,
    autolinks: Vec<Range<usize>>,
}

impl<'source> DocumentCollector<'source> {
    fn new(source: &'source str) -> Self {
        Self {
            source,
            text: None,
            segment: None,
            starts_line: true,
            heading: None,
            cell_end: None,
            skipped_depth: 0,
            link_depth: 0,
            container_depth: 0,
            rejected_until: 0,
            autolinks: Vec::new(),
        }
    }

    fn collect(&mut self, event: MarkdownEvent<'_>, range: Range<usize>, scan: &mut MarkdownScan) {
        if self.skipped_depth > 0 {
            match event {
                MarkdownEvent::Start(_) => self.skipped_depth += 1,
                MarkdownEvent::End(_) => self.skipped_depth -= 1,
                MarkdownEvent::Text(_)
                | MarkdownEvent::Code(_)
                | MarkdownEvent::InlineMath(_)
                | MarkdownEvent::DisplayMath(_)
                | MarkdownEvent::Html(_)
                | MarkdownEvent::InlineHtml(_)
                | MarkdownEvent::FootnoteReference(_)
                | MarkdownEvent::SoftBreak
                | MarkdownEvent::HardBreak
                | MarkdownEvent::Rule
                | MarkdownEvent::TaskListMarker(_) => {}
            }
            return;
        }
        if !matches!(event, MarkdownEvent::End(_)) {
            self.extend_heading_content(&range);
        }
        match event {
            MarkdownEvent::Text(text) => {
                if range.is_empty() {
                    return;
                }
                if self.source.get(range.clone()) == Some(&*text) {
                    self.extend_segment(&range);
                } else {
                    self.finish_segment();
                }
                self.starts_line = false;
                self.extend_text(range);
            }
            MarkdownEvent::SoftBreak => {
                self.finish_segment();
                self.starts_line = true;
                self.extend_text(range);
            }
            MarkdownEvent::HardBreak => {
                self.finish_text(scan);
                self.starts_line = true;
            }
            MarkdownEvent::Start(tag) => {
                self.finish_text(scan);
                self.starts_line = true;
                self.open(tag, range);
            }
            MarkdownEvent::End(tag) => {
                self.finish_text(scan);
                self.starts_line = false;
                self.close(tag, scan);
            }
            MarkdownEvent::Code(_)
            | MarkdownEvent::InlineMath(_)
            | MarkdownEvent::DisplayMath(_)
            | MarkdownEvent::Html(_)
            | MarkdownEvent::InlineHtml(_)
            | MarkdownEvent::FootnoteReference(_)
            | MarkdownEvent::Rule
            | MarkdownEvent::TaskListMarker(_) => {
                self.finish_text(scan);
                self.starts_line = false;
            }
        }
    }

    fn open(&mut self, tag: Tag<'_>, range: Range<usize>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.heading = Some(OpenHeading {
                    depth: level as u8,
                    range: self.heading_range(range),
                    content: None,
                });
            }
            Tag::Link { .. } => {
                if self.source.as_bytes().get(range.start) == Some(&b'[') {
                    self.link_depth += 1;
                } else {
                    self.skipped_depth = 1;
                    self.starts_line = false;
                }
            }
            Tag::Image { .. } => {
                self.skipped_depth = 1;
                self.starts_line = false;
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) => {
                self.skipped_depth = 1;
            }
            Tag::TableCell => self.cell_end = Some(range.end),
            Tag::BlockQuote(_) | Tag::Item | Tag::FootnoteDefinition(_) => {
                self.container_depth += 1;
            }
            Tag::Paragraph
            | Tag::List(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableRow
            | Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript => {}
        }
    }

    fn close(&mut self, tag: TagEnd, scan: &mut MarkdownScan) {
        match tag {
            TagEnd::Heading(_) => {
                if let Some(heading) = self.heading.take() {
                    collect_heading(heading, self.source, &mut scan.headings, &mut scan.errors);
                }
            }
            TagEnd::Link => self.link_depth = self.link_depth.saturating_sub(1),
            TagEnd::TableCell => self.cell_end = None,
            TagEnd::BlockQuote(_) | TagEnd::Item | TagEnd::FootnoteDefinition => {
                self.container_depth = self.container_depth.saturating_sub(1);
            }
            TagEnd::Paragraph
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::List(_)
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::Image
            | TagEnd::MetadataBlock(_) => {}
        }
    }

    fn heading_range(&self, range: Range<usize>) -> Range<usize> {
        let bytes = self.source.as_bytes();
        let mut start = range.start;
        if self.container_depth == 0 {
            while start > 0 && matches!(bytes.get(start - 1), Some(&b' ' | &b'\t')) {
                start -= 1;
            }
        }
        let block = self.source.get(range.clone()).unwrap_or_default();
        let content = block.strip_suffix('\n').unwrap_or(block);
        let content = content.strip_suffix('\r').unwrap_or(content);
        start..range.start + content.len()
    }

    fn extend_heading_content(&mut self, range: &Range<usize>) {
        let Some(heading) = &mut self.heading else {
            return;
        };
        if range.is_empty() {
            return;
        }
        match &mut heading.content {
            Some(content) => content.end = content.end.max(range.end),
            None => heading.content = Some(range.clone()),
        }
    }

    fn extend_text(&mut self, range: Range<usize>) {
        match &mut self.text {
            Some(text) => text.end = text.end.max(range.end),
            None => self.text = Some(range),
        }
    }

    fn extend_segment(&mut self, range: &Range<usize>) {
        if let Some(segment) = &mut self.segment
            && segment.range.end == range.start
        {
            segment.range.end = range.end;
            return;
        }
        self.finish_segment();
        self.segment = Some(LiteralSegment {
            range: range.clone(),
            starts_line: self.starts_line,
        });
    }

    fn finish_segment(&mut self) {
        if let Some(segment) = self.segment.take() {
            scan_autolink_literals(
                self.source,
                &segment,
                self.cell_end.unwrap_or(self.source.len()),
                self.link_depth > 0,
                &mut self.rejected_until,
                &mut self.autolinks,
            );
        }
    }

    fn finish_text(&mut self, scan: &mut MarkdownScan) {
        self.finish_segment();
        if let Some(text) = self.text.take() {
            scan.scannable_ranges.push(text);
        }
    }
}

fn scan_autolink_literals(
    source: &str,
    segment: &LiteralSegment,
    limit: usize,
    inside_link: bool,
    rejected_until: &mut usize,
    autolinks: &mut Vec<Range<usize>>,
) {
    let bytes = source.as_bytes();
    let mut floor = autolinks.last().map_or(segment.range.start, |autolink| {
        autolink.end.max(segment.range.start)
    });
    let mut cursor = floor;
    while cursor < segment.range.end {
        let autolink = match bytes.get(cursor) {
            Some(b'h' | b'H' | b'w' | b'W') if cursor >= *rejected_until => {
                let previous = if cursor == segment.range.start && segment.starts_line {
                    None
                } else {
                    cursor
                        .checked_sub(1)
                        .and_then(|index| bytes.get(index).copied())
                };
                match web_autolink_domain(bytes, cursor, previous)
                    .map(|domain| web_autolink_end(source, domain, limit))
                {
                    Some(Ok(end)) => Some(cursor..end),
                    Some(Err(position)) => {
                        *rejected_until = position;
                        None
                    }
                    None => None,
                }
            }
            Some(b'@') if !inside_link => {
                email_autolink(bytes, floor..segment.range.end, cursor)
            }
            Some(_) | None => None,
        };
        match autolink {
            Some(autolink) => {
                floor = autolink.end;
                cursor = autolink.end;
                autolinks.push(autolink);
            }
            None => cursor += 1,
        }
    }
}

fn web_autolink_domain(bytes: &[u8], start: usize, previous: Option<u8>) -> Option<usize> {
    let starts_with = |prefix: &str| {
        bytes
            .get(start..start + prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    };
    if starts_with("www.") {
        return matches!(
            previous,
            None | Some(b'\t' | b'\n' | b'\r' | b' ' | b'(' | b'*' | b'_' | b'[' | b']' | b'~')
        )
        .then_some(start);
    }
    if previous.is_some_and(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    ["https://", "http://"]
        .into_iter()
        .find(|protocol| starts_with(protocol))
        .map(|protocol| start + protocol.len())
}

fn web_autolink_end(source: &str, domain: usize, limit: usize) -> Result<usize, usize> {
    let mut continues_until = domain;
    let mut ends_at = |position: usize| {
        if position < continues_until {
            return false;
        }
        match autolink_trail_continuation(source, position) {
            Some(continuation) => {
                continues_until = continuation;
                false
            }
            None => true,
        }
    };
    let mut path = limit;
    let mut seen = false;
    let mut penultimate_underscore = false;
    let mut last_underscore = false;
    let mut penultimate_label = domain;
    let mut last_label = domain;
    for (offset, character) in source.get(domain..limit).unwrap_or_default().char_indices() {
        let position = domain + offset;
        let continues = match character {
            '.' | '_' if ends_at(position) => false,
            '.' => {
                penultimate_underscore = last_underscore;
                last_underscore = false;
                penultimate_label = last_label;
                last_label = position + 1;
                true
            }
            '_' => {
                last_underscore = true;
                true
            }
            '-' => true,
            _ => {
                let alphanumeric = character.is_alphanumeric();
                seen |= alphanumeric;
                alphanumeric
            }
        };
        if !continues {
            path = position;
            break;
        }
    }
    if !seen {
        return Err(domain);
    }
    if penultimate_underscore || last_underscore {
        return Err(penultimate_label);
    }
    let mut opened = 0_usize;
    let mut closed = 0_usize;
    for (offset, character) in source.get(path..limit).unwrap_or_default().char_indices() {
        let position = path + offset;
        match character {
            '(' => opened += 1,
            ')' if closed < opened => closed += 1,
            '!' | '"' | '&' | '\'' | ')' | '*' | ',' | '.' | ':' | ';' | '<' | '?' | ']' | '_'
            | '~' => {
                if ends_at(position) {
                    return Ok(position);
                }
                if character == ')' {
                    closed += 1;
                }
            }
            _ => {
                if character.is_whitespace() {
                    return Ok(position);
                }
            }
        }
    }
    Ok(limit)
}

fn autolink_trail_continuation(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut cursor = start;
    loop {
        match bytes.get(cursor) {
            Some(
                b'!' | b'"' | b'\'' | b')' | b'*' | b',' | b'.' | b':' | b';' | b'?' | b'_' | b'~',
            ) => cursor += 1,
            Some(b'&') => {
                let name = cursor + 1;
                let length = bytes
                    .get(name..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphabetic())
                    .count();
                if length == 0 || bytes.get(name + length) != Some(&b';') {
                    return Some(name);
                }
                cursor = name + length + 1;
            }
            Some(b'<') | None => return None,
            Some(b']') => {
                cursor += 1;
                if matches!(
                    bytes.get(cursor),
                    None | Some(b'\t' | b'\n' | b'\r' | b' ' | b'(' | b'[')
                ) {
                    return None;
                }
            }
            Some(_) => {
                let next = source.get(cursor..).and_then(|rest| rest.chars().next());
                return next
                    .is_some_and(|character| !character.is_whitespace())
                    .then_some(cursor);
            }
        }
    }
}

fn email_autolink(bytes: &[u8], bounds: Range<usize>, at: usize) -> Option<Range<usize>> {
    let mut start = at;
    while start > bounds.start
        && bytes.get(start - 1).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.' | b'_')
        })
    {
        start -= 1;
    }
    if start == at || (start > bounds.start && bytes.get(start - 1) == Some(&b'/')) {
        return None;
    }
    let mut allows_slash = false;
    if start > bounds.start && bytes.get(start - 1) == Some(&b':') {
        let colon = start - 1;
        let mut scheme = colon;
        while scheme > bounds.start
            && bytes
                .get(scheme - 1)
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
        {
            scheme -= 1;
        }
        let name = bytes.get(scheme..colon).unwrap_or_default();
        allows_slash = name.eq_ignore_ascii_case(b"xmpp");
        if allows_slash || name.eq_ignore_ascii_case(b"mailto") {
            start = scheme;
        }
    }
    let domain = at + 1;
    let mut end = domain;
    let mut dotted = false;
    while end < bounds.end {
        match bytes.get(end) {
            Some(b'-' | b'_') => {}
            Some(b'/') if allows_slash => {}
            Some(b'.')
                if end + 1 < bounds.end
                    && bytes
                        .get(end + 1)
                        .is_some_and(|byte| byte.is_ascii_alphanumeric()) =>
            {
                dotted = true;
            }
            Some(byte) if byte.is_ascii_alphanumeric() => {}
            Some(_) | None => break,
        }
        end += 1;
    }
    let ends_in_letter = end > domain
        && bytes
            .get(end - 1)
            .is_some_and(|byte| byte.is_ascii_alphabetic());
    (dotted && ends_in_letter).then_some(start..end)
}

fn collect_heading(
    heading: OpenHeading,
    source: &str,
    headings: &mut Vec<MarkdownHeading>,
    errors: &mut Vec<MarkdownError>,
) {
    let OpenHeading {
        depth,
        range,
        content,
    } = heading;
    let (content_start, content_end) = match content {
        Some(content) => (content.start, content.end),
        None => {
            let start = heading_content_start(source, &range);
            (start, start)
        }
    };
    let mut visible_end = content_end;
    while visible_end > content_start
        && matches!(source.as_bytes().get(visible_end - 1), Some(&b' ' | &b'\t'))
    {
        visible_end -= 1;
    }
    let mut text_end = visible_end;
    let mut anchor = None;
    if let Some((token_start, token_end)) = anchor_token(source, content_start, visible_end) {
        match source
            .get(token_start + 2..token_end - 1)
            .filter(|id| valid_anchor_id(id))
        {
            Some(id) => {
                anchor = Some(MarkdownAnchor {
                    id: id.to_owned(),
                    range: token_start..token_end,
                    id_range: token_start + 2..token_end - 1,
                });
                text_end = token_start;
                while text_end > content_start
                    && matches!(source.as_bytes().get(text_end - 1), Some(&b' ' | &b'\t'))
                {
                    text_end -= 1;
                }
            }
            None => errors.push(MarkdownError::InvalidAnchor {
                range: token_start..token_end,
            }),
        }
    }
    headings.push(MarkdownHeading {
        depth,
        section_range: range.start..range.start,
        range,
        text_range: content_start..text_end,
        anchor,
    });
}

fn heading_content_start(source: &str, heading_range: &Range<usize>) -> usize {
    let bytes = source.as_bytes();
    let mut cursor = heading_range.start;
    while cursor < heading_range.end && bytes.get(cursor) == Some(&b'#') {
        cursor += 1;
    }
    while cursor < heading_range.end && matches!(bytes.get(cursor), Some(&b' ' | &b'\t')) {
        cursor += 1;
    }
    cursor
}

fn anchor_token(source: &str, content_start: usize, visible_end: usize) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    if visible_end <= content_start || bytes.get(visible_end.checked_sub(1)?) != Some(&b'}') {
        return None;
    }
    let mut start = visible_end - 1;
    while start > content_start {
        if matches!(bytes.get(start - 1), Some(&b' ' | &b'\t')) {
            break;
        }
        start -= 1;
    }
    if source.get(start..visible_end)?.starts_with("{#") {
        Some((start, visible_end))
    } else {
        None
    }
}

fn valid_anchor_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() > 64 {
        return false;
    }
    matches!(bytes.first(), Some(byte) if byte.is_ascii_lowercase())
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
        })
}

fn normalize_scannable_ranges(ranges: &mut Vec<Range<usize>>) {
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges.drain(..) {
        if range.start >= range.end {
            continue;
        }
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    *ranges = merged;
}

fn exclude_ranges(ranges: &mut Vec<Range<usize>>, excluded: &[Range<usize>]) {
    if excluded.is_empty() {
        return;
    }
    let mut remaining = Vec::with_capacity(ranges.len() + excluded.len());
    let mut gaps = excluded.iter().peekable();
    for range in ranges.drain(..) {
        let mut start = range.start;
        while let Some(gap) = gaps.next_if(|gap| gap.end <= range.end) {
            if start < gap.start {
                remaining.push(start..gap.start);
            }
            start = start.max(gap.end);
        }
        let end = gaps
            .peek()
            .map_or(range.end, |gap| gap.start.min(range.end));
        if start < end {
            remaining.push(start..end);
        }
    }
    *ranges = remaining;
}

fn assign_section_ranges(headings: &mut [MarkdownHeading], source_len: usize) {
    let mut open: Vec<usize> = Vec::new();
    for index in 0..headings.len() {
        let depth = headings[index].depth;
        while let Some(&top) = open.last() {
            if headings[top].depth < depth {
                break;
            }
            headings[top].section_range = headings[top].range.start..headings[index].range.start;
            open.pop();
        }
        open.push(index);
    }
    for &index in &open {
        headings[index].section_range = headings[index].range.start..source_len;
    }
}

fn trim_heading_anchor_ranges(ranges: &mut Vec<Range<usize>>, headings: &[MarkdownHeading]) {
    let mut heading_index = 0;
    ranges.retain_mut(|range| {
        while headings
            .get(heading_index)
            .is_some_and(|heading| heading.range.end <= range.start)
        {
            heading_index += 1;
        }
        let Some(heading) = headings.get(heading_index) else {
            return true;
        };
        if range.start < heading.range.start {
            return true;
        }
        if range.end > heading.text_range.end {
            range.end = heading.text_range.end;
        }
        range.start < range.end
    });
}

fn report_duplicate_anchors(headings: &[MarkdownHeading], errors: &mut Vec<MarkdownError>) {
    let mut seen: HashMap<&str, Range<usize>> = HashMap::new();
    for heading in headings {
        let Some(anchor) = heading.anchor() else {
            continue;
        };
        match seen.get(anchor.id()) {
            Some(first) => errors.push(MarkdownError::DuplicateAnchor {
                range: anchor.range(),
                first: first.clone(),
            }),
            None => {
                seen.insert(anchor.id(), anchor.range());
            }
        }
    }
}

enum FrontMatterBounds {
    Absent,
    Unclosed {
        range: Range<usize>,
    },
    Closed {
        block: Range<usize>,
        content: Range<usize>,
    },
}

fn bom_length(source: &str) -> usize {
    if source.starts_with('\u{feff}') {
        BOM_BYTES
    } else {
        0
    }
}

fn front_matter_bounds(source: &str, fence: &str) -> FrontMatterBounds {
    let start = bom_length(source);
    let Some(opening_end) = fence_line_end(source, start, fence) else {
        return FrontMatterBounds::Absent;
    };
    let mut cursor = opening_end;
    while cursor < source.len() {
        if let Some(close_end) = fence_line_end(source, cursor, fence) {
            return FrontMatterBounds::Closed {
                block: start..close_end,
                content: opening_end..cursor,
            };
        }
        cursor = next_line_start(source, cursor);
    }
    FrontMatterBounds::Unclosed {
        range: start..start + fence.len(),
    }
}

fn fence_line_end(source: &str, start: usize, fence: &str) -> Option<usize> {
    if source.get(start..start + fence.len()) != Some(fence) {
        return None;
    }
    let bytes = source.as_bytes();
    let mut cursor = start + fence.len();
    while matches!(bytes.get(cursor), Some(&b' ' | &b'\t')) {
        cursor += 1;
    }
    match bytes.get(cursor) {
        None => Some(source.len()),
        Some(b'\n') => Some(cursor + 1),
        Some(b'\r') if matches!(bytes.get(cursor + 1), Some(&b'\n')) => Some(cursor + 2),
        Some(_) => None,
    }
}

fn next_line_start(source: &str, cursor: usize) -> usize {
    match source.get(cursor..).and_then(|rest| rest.find('\n')) {
        Some(offset) => cursor + offset + 1,
        None => source.len(),
    }
}

fn scan_front_matter(source: &str, errors: &mut Vec<MarkdownError>) -> Option<FrontMatter> {
    let (block, content) = match front_matter_bounds(source, YAML_FENCE) {
        FrontMatterBounds::Absent => return None,
        FrontMatterBounds::Unclosed { range } => {
            errors.push(MarkdownError::UnclosedFrontMatter { range });
            return None;
        }
        FrontMatterBounds::Closed { block, content } => (block, content),
    };
    if content.len() > MAX_FRONT_MATTER_BYTES {
        errors.push(MarkdownError::FrontMatterTooLarge { range: content });
        return None;
    }
    let Some(yaml) = source.get(content.clone()) else {
        errors.push(MarkdownError::InvalidFrontMatterYaml { range: content });
        return None;
    };
    let mut collector = CollectedEvents::default();
    let mut parser = Parser::new_from_str(yaml);
    if let Err(error) = parser.load(&mut collector, true) {
        let starts = line_starts(yaml);
        let error_offset = content.start + marker_offset(yaml, &starts, *error.marker());
        errors.push(MarkdownError::InvalidFrontMatterYaml {
            range: error_offset..error_offset,
        });
        return None;
    }
    let (root, mut yaml_errors) = build_yaml_tree(&collector.events, yaml, content.start);
    let front_matter = interpret_front_matter(root, &block, &content, &mut yaml_errors);
    errors.extend(yaml_errors);
    front_matter
}

#[derive(Default)]
struct CollectedEvents {
    events: Vec<(Event, Marker)>,
}

impl MarkedEventReceiver for CollectedEvents {
    fn on_event(&mut self, event: Event, marker: Marker) {
        self.events.push((event, marker));
    }
}

struct YamlNode {
    value: YamlValue,
    range: Range<usize>,
}

enum YamlValue {
    Scalar(String),
    Sequence(Vec<YamlNode>),
    Mapping(Vec<(YamlNode, YamlNode)>),
}

enum YamlFrame {
    Sequence {
        start: usize,
        flow: bool,
        items: Vec<YamlNode>,
    },
    Mapping {
        start: usize,
        flow: bool,
        entries: Vec<(YamlNode, YamlNode)>,
        key: Option<YamlNode>,
    },
}

fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn marker_offset(source: &str, starts: &[usize], marker: Marker) -> usize {
    let line_index = marker.line().saturating_sub(1);
    let start = starts.get(line_index).copied().unwrap_or(source.len());
    let end = starts
        .get(line_index + 1)
        .map_or(source.len(), |next| next.saturating_sub(1));
    let mut offset = start;
    for _ in 0..marker.col() {
        let Some(character) = source.get(offset..).and_then(|rest| rest.chars().next()) else {
            break;
        };
        let next = offset + character.len_utf8();
        if next > end {
            break;
        }
        offset = next;
    }
    offset.min(end)
}

fn build_yaml_tree(
    events: &[(Event, Marker)],
    yaml: &str,
    offset: usize,
) -> (Option<YamlNode>, Vec<MarkdownError>) {
    let mut root = None;
    let mut frames: Vec<YamlFrame> = Vec::new();
    let mut errors = Vec::new();
    let mut document_count = 0usize;
    let mut in_first_document = false;
    let mut skip_depth = 0usize;
    let starts = line_starts(yaml);

    for (event, marker) in events {
        let relative_mark = marker_offset(yaml, &starts, *marker);
        let event_offset = offset + relative_mark;
        match event {
            Event::StreamStart | Event::StreamEnd | Event::Nothing => {}
            Event::DocumentStart => {
                document_count += 1;
                if document_count == 1 {
                    in_first_document = true;
                } else {
                    in_first_document = false;
                    errors.push(MarkdownError::MultipleFrontMatterDocuments {
                        range: event_offset..event_offset,
                    });
                }
            }
            Event::DocumentEnd => in_first_document = false,
            Event::Alias(_) => {
                if skip_depth > 0 || !in_first_document {
                    continue;
                }
                errors.push(MarkdownError::FrontMatterAlias {
                    range: event_offset..event_offset,
                });
                add_yaml_node(
                    YamlNode {
                        value: YamlValue::Scalar(String::new()),
                        range: event_offset..event_offset,
                    },
                    &mut frames,
                    &mut root,
                    &mut errors,
                );
            }
            Event::Scalar(value, style, anchor, tag) => {
                if skip_depth > 0 || !in_first_document {
                    continue;
                }
                if *anchor != 0 {
                    errors.push(MarkdownError::FrontMatterAnchor {
                        range: event_offset..event_offset,
                    });
                }
                if tag.is_some() {
                    errors.push(MarkdownError::FrontMatterTag {
                        range: event_offset..event_offset,
                    });
                }
                let awaits_key =
                    matches!(frames.last(), Some(YamlFrame::Mapping { key: None, .. }));
                let in_flow = matches!(
                    frames.last(),
                    Some(YamlFrame::Sequence { flow: true, .. })
                        | Some(YamlFrame::Mapping { flow: true, .. })
                );
                let range =
                    scalar_source_range(yaml, relative_mark, *style, value, awaits_key, in_flow);
                add_yaml_node(
                    YamlNode {
                        value: YamlValue::Scalar(value.clone()),
                        range: offset + range.start..offset + range.end,
                    },
                    &mut frames,
                    &mut root,
                    &mut errors,
                );
            }
            Event::SequenceStart(anchor, tag) => {
                if skip_depth > 0 {
                    skip_depth += 1;
                    continue;
                }
                if !in_first_document {
                    continue;
                }
                if *anchor != 0 {
                    errors.push(MarkdownError::FrontMatterAnchor {
                        range: event_offset..event_offset,
                    });
                }
                if tag.is_some() {
                    errors.push(MarkdownError::FrontMatterTag {
                        range: event_offset..event_offset,
                    });
                }
                if frames.len() >= MAX_YAML_DEPTH {
                    errors.push(MarkdownError::InvalidFrontMatterValue {
                        range: event_offset..event_offset,
                    });
                    if let Some(YamlFrame::Mapping { key, .. }) = frames.last_mut() {
                        *key = None;
                    }
                    skip_depth = 1;
                    continue;
                }
                frames.push(YamlFrame::Sequence {
                    start: event_offset,
                    flow: is_flow_collection_start(yaml, relative_mark),
                    items: Vec::new(),
                });
            }
            Event::MappingStart(anchor, tag) => {
                if skip_depth > 0 {
                    skip_depth += 1;
                    continue;
                }
                if !in_first_document {
                    continue;
                }
                if *anchor != 0 {
                    errors.push(MarkdownError::FrontMatterAnchor {
                        range: event_offset..event_offset,
                    });
                }
                if tag.is_some() {
                    errors.push(MarkdownError::FrontMatterTag {
                        range: event_offset..event_offset,
                    });
                }
                if frames.len() >= MAX_YAML_DEPTH {
                    errors.push(MarkdownError::InvalidFrontMatterValue {
                        range: event_offset..event_offset,
                    });
                    if let Some(YamlFrame::Mapping { key, .. }) = frames.last_mut() {
                        *key = None;
                    }
                    skip_depth = 1;
                    continue;
                }
                frames.push(YamlFrame::Mapping {
                    start: event_offset,
                    flow: is_flow_collection_start(yaml, relative_mark),
                    entries: Vec::new(),
                    key: None,
                });
            }
            Event::SequenceEnd => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                    continue;
                }
                if !in_first_document {
                    continue;
                }
                match frames.pop() {
                    Some(YamlFrame::Sequence { start, items, .. }) => add_yaml_node(
                        YamlNode {
                            value: YamlValue::Sequence(items),
                            range: start..event_offset,
                        },
                        &mut frames,
                        &mut root,
                        &mut errors,
                    ),
                    Some(_) => {
                        errors.push(MarkdownError::InvalidFrontMatterValue {
                            range: event_offset..event_offset,
                        });
                    }
                    None => errors.push(MarkdownError::InvalidFrontMatterValue {
                        range: event_offset..event_offset,
                    }),
                }
            }
            Event::MappingEnd => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                    continue;
                }
                if !in_first_document {
                    continue;
                }
                match frames.pop() {
                    Some(YamlFrame::Mapping {
                        start,
                        entries,
                        key,
                        ..
                    }) => {
                        if let Some(pending) = key {
                            errors.push(MarkdownError::InvalidFrontMatterValue {
                                range: pending.range,
                            });
                        }
                        add_yaml_node(
                            YamlNode {
                                value: YamlValue::Mapping(entries),
                                range: start..event_offset,
                            },
                            &mut frames,
                            &mut root,
                            &mut errors,
                        );
                    }
                    Some(_) => {
                        errors.push(MarkdownError::InvalidFrontMatterValue {
                            range: event_offset..event_offset,
                        });
                    }
                    None => errors.push(MarkdownError::InvalidFrontMatterValue {
                        range: event_offset..event_offset,
                    }),
                }
            }
        }
    }

    if !frames.is_empty() {
        errors.push(MarkdownError::InvalidFrontMatterValue {
            range: offset..offset + yaml.len(),
        });
    }
    (root, errors)
}

fn add_yaml_node(
    node: YamlNode,
    frames: &mut [YamlFrame],
    root: &mut Option<YamlNode>,
    errors: &mut Vec<MarkdownError>,
) {
    match frames.last_mut() {
        None => {
            if root.is_some() {
                errors.push(MarkdownError::InvalidFrontMatterValue { range: node.range });
            } else {
                *root = Some(node);
            }
        }
        Some(YamlFrame::Sequence { items, .. }) => items.push(node),
        Some(YamlFrame::Mapping { entries, key, .. }) => match key.take() {
            Some(pending_key) => entries.push((pending_key, node)),
            None => *key = Some(node),
        },
    }
}

fn is_flow_collection_start(yaml: &str, offset: usize) -> bool {
    matches!(yaml.as_bytes().get(offset), Some(b'[' | b'{'))
}

fn scalar_source_range(
    yaml: &str,
    start: usize,
    style: TScalarStyle,
    value: &str,
    awaits_key: bool,
    in_flow: bool,
) -> Range<usize> {
    let start = start.min(yaml.len());
    match style {
        TScalarStyle::Plain if value.is_empty() => start..start,
        TScalarStyle::Plain if awaits_key => plain_key_range(yaml, start, in_flow),
        TScalarStyle::Plain => plain_value_range(yaml, start, in_flow),
        TScalarStyle::SingleQuoted => quoted_range(yaml, start, b'\''),
        TScalarStyle::DoubleQuoted => quoted_range(yaml, start, b'"'),
        TScalarStyle::Literal | TScalarStyle::Folded if value.is_empty() => start..start,
        TScalarStyle::Literal | TScalarStyle::Folded => block_scalar_range(yaml, start),
    }
}

fn flow_scalar_end(byte: u8, in_flow: bool) -> bool {
    in_flow && matches!(byte, b',' | b'[' | b']' | b'{' | b'}')
}

fn colon_ends_key(next: Option<&u8>, in_flow: bool) -> bool {
    match next {
        None => true,
        Some(&b' ' | &b'\t' | &b'\n' | &b'\r') => true,
        Some(&b',' | &b'[' | &b']' | &b'{' | &b'}') => in_flow,
        Some(_) => false,
    }
}

fn plain_value_range(yaml: &str, start: usize, in_flow: bool) -> Range<usize> {
    let bytes = yaml.as_bytes();
    let mut end = start;
    let mut boundary = true;
    while let Some(byte) = bytes.get(end) {
        match byte {
            b'\n' | b'\r' => break,
            b'#' if boundary => break,
            _ if flow_scalar_end(*byte, in_flow) => break,
            _ => {}
        }
        boundary = matches!(byte, &b' ' | &b'\t');
        end += 1;
    }
    while end > start && matches!(bytes.get(end - 1), Some(&b' ' | &b'\t')) {
        end -= 1;
    }
    start..end
}

fn plain_key_range(yaml: &str, start: usize, in_flow: bool) -> Range<usize> {
    let bytes = yaml.as_bytes();
    let mut end = start;
    while let Some(byte) = bytes.get(end) {
        match byte {
            b'\n' | b'\r' => break,
            b':' if colon_ends_key(bytes.get(end + 1), in_flow) => break,
            b'#' if end == start || matches!(bytes.get(end - 1), Some(&b' ' | &b'\t')) => break,
            _ if flow_scalar_end(*byte, in_flow) => break,
            _ => {}
        }
        end += 1;
    }
    while end > start && matches!(bytes.get(end - 1), Some(&b' ' | &b'\t')) {
        end -= 1;
    }
    start..end
}

fn quoted_range(yaml: &str, start: usize, quote: u8) -> Range<usize> {
    let bytes = yaml.as_bytes();
    let mut cursor = start + 1;
    while let Some(byte) = bytes.get(cursor) {
        if quote == b'"' && *byte == b'\\' {
            cursor += 2;
            continue;
        }
        if *byte == quote {
            if quote == b'\'' && matches!(bytes.get(cursor + 1), Some(&b'\'')) {
                cursor += 2;
                continue;
            }
            return start..cursor + 1;
        }
        cursor += 1;
    }
    start..yaml.len()
}

fn block_scalar_range(yaml: &str, start: usize) -> Range<usize> {
    let line_start = match yaml.get(..start).and_then(|prefix| prefix.rfind('\n')) {
        Some(index) => index + 1,
        None => 0,
    };
    let root_scalar = start == line_start;
    let mut cursor = line_start;
    let mut end = start;
    let mut first_line = true;
    let mut header_indent = 0usize;
    let mut body_indent: Option<usize> = None;
    while cursor < yaml.len() {
        let line_end = match yaml.get(cursor..).and_then(|rest| rest.find('\n')) {
            Some(offset) => cursor + offset,
            None => yaml.len(),
        };
        let content_end = if line_end > cursor && yaml.as_bytes().get(line_end - 1) == Some(&b'\r')
        {
            line_end - 1
        } else {
            line_end
        };
        let line = yaml.get(cursor..content_end).unwrap_or("");
        if first_line {
            header_indent = line.len() - line.trim_start_matches(' ').len();
            end = content_end;
            first_line = false;
        } else if line.trim().is_empty() {
            end = content_end;
        } else {
            let leading = line.len() - line.trim_start_matches(' ').len();
            match body_indent {
                Some(indent) if leading >= indent => {
                    end = content_end;
                }
                None if root_scalar || leading > header_indent => {
                    body_indent = Some(leading);
                    end = content_end;
                }
                _ => break,
            }
        }
        cursor = line_end + 1;
    }
    start..end
}

fn interpret_front_matter(
    root: Option<YamlNode>,
    block: &Range<usize>,
    content: &Range<usize>,
    errors: &mut Vec<MarkdownError>,
) -> Option<FrontMatter> {
    let Some(root) = root else {
        errors.push(MarkdownError::FrontMatterNotMapping {
            range: content.clone(),
        });
        return None;
    };
    let YamlValue::Mapping(entries) = root.value else {
        errors.push(MarkdownError::FrontMatterNotMapping { range: root.range });
        return None;
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut id = None;
    let mut kind = None;
    let mut name = None;
    let mut summary = None;
    let mut aliases = Vec::new();
    let mut section_aliases = Vec::new();
    for (key, value) in entries {
        let YamlValue::Scalar(key_text) = key.value else {
            errors.push(MarkdownError::InvalidFrontMatterValue { range: key.range });
            continue;
        };
        if !seen.insert(key_text.clone()) {
            errors.push(MarkdownError::DuplicateFrontMatterKey { range: key.range });
            continue;
        }
        match key_text.as_str() {
            "id" => id = front_matter_text(value, errors),
            "kind" => kind = front_matter_text(value, errors),
            "name" => name = front_matter_text(value, errors),
            "summary" => summary = front_matter_text(value, errors),
            "aliases" => aliases = front_matter_text_list(value, errors),
            "section_aliases" => section_aliases = section_alias_list(value, errors),
            _ => errors.push(MarkdownError::UnknownFrontMatterKey { range: key.range }),
        }
    }
    for field in ["id", "kind", "name"] {
        if !seen.contains(field) {
            errors.push(MarkdownError::MissingFrontMatterField {
                field,
                range: content.clone(),
            });
        }
    }
    let required = match (id, kind, name) {
        (Some(id), Some(kind), Some(name)) => Some((id, kind, name)),
        _ => None,
    };
    let (id, kind, name) = required?;
    if !errors.is_empty() {
        return None;
    }
    Some(FrontMatter {
        block_range: block.clone(),
        content_range: content.clone(),
        id,
        kind,
        name,
        summary,
        aliases,
        section_aliases,
    })
}

fn front_matter_text(value: YamlNode, errors: &mut Vec<MarkdownError>) -> Option<FrontMatterText> {
    match value.value {
        YamlValue::Scalar(text) => Some(FrontMatterText {
            text,
            range: value.range,
        }),
        _ => {
            errors.push(MarkdownError::InvalidFrontMatterValue { range: value.range });
            None
        }
    }
}

fn front_matter_text_list(
    value: YamlNode,
    errors: &mut Vec<MarkdownError>,
) -> Vec<FrontMatterText> {
    match value.value {
        YamlValue::Sequence(items) => items
            .into_iter()
            .filter_map(|item| front_matter_text(item, errors))
            .collect(),
        _ => {
            errors.push(MarkdownError::InvalidFrontMatterValue { range: value.range });
            Vec::new()
        }
    }
}

fn section_alias_list(value: YamlNode, errors: &mut Vec<MarkdownError>) -> Vec<SectionAliases> {
    let YamlValue::Mapping(entries) = value.value else {
        errors.push(MarkdownError::InvalidFrontMatterValue { range: value.range });
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut section_aliases = Vec::new();
    for (key, value) in entries {
        let Some(section) = front_matter_text(key, errors) else {
            continue;
        };
        if !seen.insert(section.text().to_owned()) {
            errors.push(MarkdownError::DuplicateFrontMatterKey {
                range: section.range(),
            });
            continue;
        }
        let aliases = front_matter_text_list(value, errors);
        section_aliases.push(SectionAliases { section, aliases });
    }
    section_aliases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_yaml_documents_are_rejected() {
        let yaml = "id: a\n...\n---\nid: b\n";
        let mut collector = CollectedEvents::default();
        let mut parser = Parser::new_from_str(yaml);
        parser
            .load(&mut collector, true)
            .expect("the probe document parses");
        let (root, errors) = build_yaml_tree(&collector.events, yaml, 0);
        assert!(root.is_some());
        assert!(
            errors
                .iter()
                .any(|error| matches!(error, MarkdownError::MultipleFrontMatterDocuments { .. }))
        );
    }

    #[test]
    fn skipping_over_depth_mapping_does_not_desync_following_entries() {
        let yaml = "a:
  b:
    c:
      d:
        e:
          f:
            g:
              too_deep:
                x: 1
              sibling: ok
";
        let mut collector = CollectedEvents::default();
        let mut parser = Parser::new_from_str(yaml);
        parser
            .load(&mut collector, true)
            .expect("the deep probe document parses");
        let (root, errors) = build_yaml_tree(&collector.events, yaml, 0);
        assert!(
            errors
                .iter()
                .any(|error| matches!(error, MarkdownError::InvalidFrontMatterValue { .. }))
        );
        let mut current = root.expect("root mapping exists");
        for _ in 0..7 {
            let YamlValue::Mapping(mut entries) = current.value else {
                panic!("expected mapping");
            };
            current = entries.remove(0).1;
        }
        let YamlValue::Mapping(entries) = current.value else {
            panic!("expected innermost mapping");
        };
        assert_eq!(entries.len(), 1);
        assert!(matches!(&entries[0].0.value, YamlValue::Scalar(key) if key == "sibling"));
        assert!(matches!(&entries[0].1.value, YamlValue::Scalar(value) if value == "ok"));
    }

    #[test]
    fn bom_prefixed_front_matter_is_excluded_from_body_scan_and_preserves_offsets() {
        let source = "\u{feff}---\nid: chapter-1\nkind: chapter\nname: \"Prologue @{hero}\"\n---\n\n# Opening\n\nBody @{hero} text\n";
        let scan = scan_markdown(source);
        assert!(scan.front_matter.is_some());
        assert_eq!(scan.headings.len(), 1);
        assert_eq!(&source[scan.headings[0].text_range.clone()], "Opening");
        for range in &scan.scannable_ranges {
            let slice = &source[range.clone()];
            assert!(!slice.contains("chapter-1"), "front matter leaked: {slice}");
            assert!(!slice.contains("Prologue"), "front matter leaked: {slice}");
        }
        assert!(
            scan.scannable_ranges
                .iter()
                .any(|range| &source[range.clone()] == "Body @{hero} text")
        );
    }
}
