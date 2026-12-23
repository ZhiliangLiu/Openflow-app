use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::iter;
use std::ops::Range;

pub const MAX_IDENTIFIER_BYTES: usize = 64;
pub const MAX_REFERENCE_BYTES: usize = 1024;
pub const MAX_REFERENCES_PER_SOURCE: usize = 4096;

const REFERENCE_PREFIX: &str = "@{";
const MEDIA_PREFIX: &str = "media:";
const HEX_DIGITS: [u8; 16] = *b"0123456789ABCDEF";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum IdentifierRole {
    Root,
    Member,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Identifier<'source> {
    role: IdentifierRole,
    text: &'source str,
    span: Range<usize>,
}

impl<'source> Identifier<'source> {
    pub fn role(&self) -> IdentifierRole {
        self.role
    }

    pub fn text(&self) -> &'source str {
        self.text
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    pub fn rewrite(&self, current_source: &str, replacement: &str) -> Result<String, RewriteError> {
        if !is_identifier(replacement) {
            return Err(RewriteError::InvalidReplacement);
        }
        if current_source.get(self.span.clone()) != Some(self.text) {
            return Err(RewriteError::SourceChanged);
        }
        let prefix = current_source
            .get(..self.span.start)
            .ok_or(RewriteError::SourceChanged)?;
        let suffix = current_source
            .get(self.span.end..)
            .ok_or(RewriteError::SourceChanged)?;
        let mut rewritten = String::with_capacity(prefix.len() + replacement.len() + suffix.len());
        rewritten.push_str(prefix);
        rewritten.push_str(replacement);
        rewritten.push_str(suffix);
        Ok(rewritten)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum RewriteError {
    InvalidReplacement,
    SourceChanged,
}

impl fmt::Display for RewriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidReplacement => {
                formatter.write_str("replacement is not a valid identifier")
            }
            Self::SourceChanged => {
                formatter.write_str("current source no longer holds the parsed identifier")
            }
        }
    }
}

impl Error for RewriteError {}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TimeMilliseconds(u64);

impl TimeMilliseconds {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn from_milliseconds(value: u64) -> Self {
        Self(value)
    }

    pub const fn as_milliseconds(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FrameIndex(u64);

impl FrameIndex {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RatioBasisPoints(u64);

impl RatioBasisPoints {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum MediaRoot {
    Imports,
    Outputs,
}

impl MediaRoot {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Imports => "imports",
            Self::Outputs => "outputs",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaSegment<'source> {
    raw: &'source str,
    decoded: Cow<'source, str>,
    span: Range<usize>,
}

impl<'source> MediaSegment<'source> {
    pub fn raw(&self) -> &'source str {
        self.raw
    }

    pub fn decoded(&self) -> &str {
        &self.decoded
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaPath<'source> {
    root: MediaRoot,
    root_span: Range<usize>,
    path_span: Range<usize>,
    span: Range<usize>,
    raw_path: &'source str,
    segments: Vec<MediaSegment<'source>>,
    decoded_path: String,
}

impl<'source> MediaPath<'source> {
    pub fn root(&self) -> MediaRoot {
        self.root
    }

    pub fn root_span(&self) -> Range<usize> {
        self.root_span.clone()
    }

    pub fn path_span(&self) -> Range<usize> {
        self.path_span.clone()
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    pub fn raw_path(&self) -> &'source str {
        self.raw_path
    }

    pub fn segments(&self) -> &[MediaSegment<'source>] {
        &self.segments
    }

    pub fn decoded_path(&self) -> &str {
        &self.decoded_path
    }

    pub fn canonical(&self) -> String {
        let mut output = String::with_capacity(self.span.end.saturating_sub(self.span.start));
        output.push_str(MEDIA_PREFIX);
        output.push_str(self.root.as_str());
        for segment in &self.segments {
            output.push('/');
            push_encoded_segment(&mut output, segment.decoded());
        }
        output
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SymbolAddress<'source> {
    root: Identifier<'source>,
    members: Vec<Identifier<'source>>,
}

impl<'source> SymbolAddress<'source> {
    pub fn root(&self) -> &Identifier<'source> {
        &self.root
    }

    pub fn members(&self) -> &[Identifier<'source>] {
        &self.members
    }

    pub fn identifiers(&self) -> impl Iterator<Item = &Identifier<'source>> {
        iter::once(&self.root).chain(self.members.iter())
    }

    pub fn span(&self) -> Range<usize> {
        match self.members.last() {
            Some(member) => self.root.span.start..member.span.end,
            None => self.root.span.clone(),
        }
    }

    pub fn canonical(&self) -> String {
        let mut output = String::with_capacity(self.span().len());
        output.push_str(self.root.text());
        for member in &self.members {
            output.push('/');
            output.push_str(member.text());
        }
        output
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Address<'source> {
    Symbol(SymbolAddress<'source>),
    Media(MediaPath<'source>),
}

impl<'source> Address<'source> {
    pub fn symbol(&self) -> Option<&SymbolAddress<'source>> {
        match self {
            Self::Symbol(symbol) => Some(symbol),
            Self::Media(_) => None,
        }
    }

    pub fn media(&self) -> Option<&MediaPath<'source>> {
        match self {
            Self::Symbol(_) => None,
            Self::Media(media) => Some(media),
        }
    }

    pub fn span(&self) -> Range<usize> {
        match self {
            Self::Symbol(symbol) => symbol.span(),
            Self::Media(media) => media.span(),
        }
    }

    pub fn canonical(&self) -> String {
        match self {
            Self::Symbol(symbol) => symbol.canonical(),
            Self::Media(media) => media.canonical(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum SelectorValue {
    Name,
    Summary,
    Desc,
    Anchor,
    Image,
    Output,
    First,
    Last,
    Time(TimeMilliseconds),
    Frame(FrameIndex),
    Ratio(RatioBasisPoints),
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selector<'source> {
    value: SelectorValue,
    text: &'source str,
    keyword_span: Range<usize>,
    argument_span: Option<Range<usize>>,
}

impl<'source> Selector<'source> {
    pub fn value(&self) -> SelectorValue {
        self.value
    }

    pub fn text(&self) -> &'source str {
        self.text
    }

    pub fn keyword_span(&self) -> Range<usize> {
        self.keyword_span.clone()
    }

    pub fn argument_span(&self) -> Option<Range<usize>> {
        self.argument_span.clone()
    }

    pub fn span(&self) -> Range<usize> {
        match &self.argument_span {
            Some(argument) => self.keyword_span.start..argument.end,
            None => self.keyword_span.clone(),
        }
    }

    fn write_canonical(&self, output: &mut String) {
        match self.value {
            SelectorValue::Name => output.push_str("name"),
            SelectorValue::Summary => output.push_str("summary"),
            SelectorValue::Desc => output.push_str("desc"),
            SelectorValue::Anchor => output.push_str("anchor"),
            SelectorValue::Image => output.push_str("image"),
            SelectorValue::Output => output.push_str("output"),
            SelectorValue::First => output.push_str("first"),
            SelectorValue::Last => output.push_str("last"),
            SelectorValue::Time(value) => {
                output.push_str("t=");
                output.push_str(value.get().to_string().as_str());
                output.push_str("ms");
            }
            SelectorValue::Frame(value) => {
                output.push_str("f=");
                output.push_str(value.get().to_string().as_str());
            }
            SelectorValue::Ratio(value) => {
                output.push_str("at=");
                output.push_str(ratio_text(value).as_str());
            }
            SelectorValue::Unknown => output.push_str(self.text),
        }
    }

    pub fn canonical(&self) -> String {
        let mut output = String::with_capacity(self.span().len());
        self.write_canonical(&mut output);
        output
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum ExpectedToken {
    Address,
    Identifier,
    MediaRoot,
    MediaSegment,
    EscapeHexDigit,
    MemberSeparatorOrSelectorOrClosingBrace,
    SelectorOrClosingBrace,
    PathSeparatorOrSelectorOrClosingBrace,
    SelectorName,
    SelectorArgument,
    TimeUnit,
    ClosingBrace,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum ReferenceDiagnosticCode {
    Unclosed,
    TooLong,
    InvalidIdentifier,
    UnexpectedToken,
    InvalidPathEscape,
    InvalidPath,
    UnknownSelector,
    InvalidArgument,
    NumericOverflow,
    RootMissing,
    RootAmbiguous,
    ScopeViolation,
    Shadowed,
    MemberMissing,
    SelectorForbidden,
    MediaMissing,
    SelectorOutOfBounds,
    ContextForbidden,
    SlotUnavailable,
}

impl ReferenceDiagnosticCode {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unclosed => "project_model.ref.unclosed",
            Self::TooLong => "project_model.ref.too_long",
            Self::InvalidIdentifier => "project_model.ref.invalid_id",
            Self::UnexpectedToken => "project_model.ref.unexpected_token",
            Self::InvalidPathEscape => "project_model.ref.invalid_path_escape",
            Self::InvalidPath => "project_model.ref.invalid_path",
            Self::UnknownSelector => "project_model.ref.unknown_selector",
            Self::InvalidArgument => "project_model.ref.invalid_argument",
            Self::NumericOverflow => "project_model.ref.numeric_overflow",
            Self::RootMissing => "project_model.ref.root_missing",
            Self::RootAmbiguous => "project_model.ref.root_ambiguous",
            Self::ScopeViolation => "project_model.ref.scope_violation",
            Self::Shadowed => "project_model.ref.shadowed",
            Self::MemberMissing => "project_model.ref.member_missing",
            Self::SelectorForbidden => "project_model.ref.selector_forbidden",
            Self::MediaMissing => "project_model.ref.media_missing",
            Self::SelectorOutOfBounds => "project_model.ref.selector_out_of_bounds",
            Self::ContextForbidden => "project_model.ref.context_forbidden",
            Self::SlotUnavailable => "project_model.ref.slot_unavailable",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntaxError {
    code: ReferenceDiagnosticCode,
    span: Range<usize>,
    expected: Option<ExpectedToken>,
}

impl SyntaxError {
    pub fn code(&self) -> ReferenceDiagnosticCode {
        self.code
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    pub fn expected(&self) -> Option<ExpectedToken> {
        self.expected
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reference<'source> {
    text: &'source str,
    span: Range<usize>,
    braced: bool,
    address: Option<Address<'source>>,
    selector: Option<Selector<'source>>,
    error: Option<SyntaxError>,
}

impl<'source> Reference<'source> {
    pub fn text(&self) -> &'source str {
        self.text
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    pub fn is_braced(&self) -> bool {
        self.braced
    }

    pub fn address(&self) -> Option<&Address<'source>> {
        self.address.as_ref()
    }

    pub fn symbol(&self) -> Option<&SymbolAddress<'source>> {
        self.address.as_ref().and_then(Address::symbol)
    }

    pub fn media(&self) -> Option<&MediaPath<'source>> {
        self.address.as_ref().and_then(Address::media)
    }

    pub fn selector(&self) -> Option<&Selector<'source>> {
        self.selector.as_ref()
    }

    pub fn error(&self) -> Option<&SyntaxError> {
        self.error.as_ref()
    }

    pub fn is_valid(&self) -> bool {
        self.error.is_none()
    }

    pub fn canonical(&self) -> String {
        if self.error.is_some() {
            return self.text.to_owned();
        }
        let mut output = String::with_capacity(self.text.len().max(REFERENCE_PREFIX.len()));
        if self.braced {
            output.push_str(REFERENCE_PREFIX);
        }
        if let Some(address) = &self.address {
            output.push_str(address.canonical().as_str());
        }
        if let Some(selector) = &self.selector {
            output.push('#');
            selector.write_canonical(&mut output);
        }
        if self.braced {
            output.push('}');
        }
        output
    }
}

pub fn is_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    match bytes.split_first() {
        Some((first, rest)) => {
            first.is_ascii_lowercase()
                && bytes.len() <= MAX_IDENTIFIER_BYTES
                && rest.iter().all(|byte| is_identifier_continue(*byte))
        }
        None => false,
    }
}

pub fn parse_reference(source: &str) -> Option<Reference<'_>> {
    let bytes = source.as_bytes();
    if bytes.first().copied() != Some(b'@') || bytes.get(1).copied() != Some(b'{') {
        return None;
    }
    let mut reference = scan_reference_at(source, 0, source.len());
    if reference.error.is_none() && reference.span.end < source.len() {
        let span = char_span_within(source, reference.span.end, source.len());
        reference.error = Some(SyntaxError {
            code: ReferenceDiagnosticCode::UnexpectedToken,
            span,
            expected: Some(ExpectedToken::ClosingBrace),
        });
    }
    Some(reference)
}

pub fn parse_address(source: &str) -> Reference<'_> {
    let parsed = parse_body(source, 0, source.len(), false);
    Reference {
        text: source,
        span: 0..source.len(),
        braced: false,
        address: parsed.address,
        selector: parsed.selector,
        error: parsed.error,
    }
}

pub fn parse_time_literal(text: &str) -> Option<TimeMilliseconds> {
    parse_time_literal_at(text, 0).ok()
}

pub fn scan_references<'source, 'ranges>(
    source: &'source str,
    ranges: &'ranges [Range<usize>],
) -> ReferenceScanner<'source, 'ranges> {
    ReferenceScanner {
        source,
        ranges,
        range_index: 0,
        cursor: 0,
        produced: 0,
    }
}

pub struct ReferenceScanner<'source, 'ranges> {
    source: &'source str,
    ranges: &'ranges [Range<usize>],
    range_index: usize,
    cursor: usize,
    produced: usize,
}

impl<'source, 'ranges> ReferenceScanner<'source, 'ranges> {
    fn current_extent(&self) -> Option<(usize, usize)> {
        let range = self.ranges.get(self.range_index)?;
        let source_length = self.source.len();
        let start = range.start.min(source_length);
        let mut end = range.end.min(source_length);
        let mut index = self.range_index.saturating_add(1);
        while let Some(next) = self.ranges.get(index) {
            let next_start = next.start.min(source_length);
            if next_start >= end {
                break;
            }
            end = end.max(next.end.min(source_length));
            index = index.saturating_add(1);
        }
        Some((start, end))
    }
}

impl<'source> Iterator for ReferenceScanner<'source, '_> {
    type Item = Reference<'source>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.produced >= MAX_REFERENCES_PER_SOURCE {
            return None;
        }
        loop {
            let (range_start, range_end) = self.current_extent()?;
            if range_start >= range_end {
                self.range_index += 1;
                continue;
            }
            let search_start = self.cursor.max(range_start);
            if search_start >= range_end {
                self.range_index += 1;
                continue;
            }
            let bytes = self.source.as_bytes();
            let found = match self.source.get(search_start..range_end) {
                Some(window) => window.find('@'),
                None => bytes
                    .get(search_start..range_end)
                    .and_then(|window| window.iter().position(|byte| *byte == b'@')),
            };
            let Some(offset) = found else {
                self.cursor = range_end;
                self.range_index += 1;
                continue;
            };
            let open = search_start + offset;
            let escaped = open > 0 && bytes.get(open - 1).copied() == Some(b'\\');
            let braced = bytes.get(open + 1).copied() == Some(b'{') && open + 2 <= range_end;
            if !braced || escaped {
                self.cursor = open + 1;
                continue;
            }
            let reference = scan_reference_at(self.source, open, range_end);
            self.produced += 1;
            self.cursor = reference.span.end.max(open + 2);
            return Some(reference);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Termination {
    Closed,
    LineBreak,
    NextOpen,
    Ampersand,
    RangeEnd,
    TooLong,
}

impl Termination {
    fn is_incomplete(self) -> bool {
        match self {
            Self::Closed | Self::Ampersand => false,
            Self::LineBreak | Self::NextOpen | Self::RangeEnd | Self::TooLong => true,
        }
    }
}

fn scan_reference_at(source: &str, start: usize, range_end: usize) -> Reference<'_> {
    let bytes = source.as_bytes();
    let hard_limit = start.saturating_add(MAX_REFERENCE_BYTES);
    let window_end = range_end.min(hard_limit).min(source.len());
    let mut index = start.saturating_add(2);
    let mut termination = Termination::RangeEnd;
    let mut body_end = window_end;
    let mut reference_end = window_end;
    while index < window_end {
        let Some(byte) = bytes.get(index).copied() else {
            break;
        };
        match byte {
            b'}' => {
                termination = Termination::Closed;
                body_end = index;
                reference_end = index.saturating_add(1);
                break;
            }
            b'\n' | b'\r' => {
                termination = Termination::LineBreak;
                body_end = index;
                reference_end = index;
                break;
            }
            b'&' => {
                termination = Termination::Ampersand;
                body_end = index;
                reference_end = index.saturating_add(1);
                break;
            }
            b'@' if index.saturating_add(1) < window_end
                && bytes.get(index + 1).copied() == Some(b'{')
                && bytes.get(index - 1).copied() != Some(b'\\') =>
            {
                termination = Termination::NextOpen;
                body_end = index;
                reference_end = index;
                break;
            }
            _ => {}
        }
        index += 1;
    }
    if termination == Termination::RangeEnd && hard_limit <= range_end {
        termination = Termination::TooLong;
    }
    let body_end = align_char_boundary(source, body_end);
    let reference_end = align_char_boundary(source, reference_end).max(start);
    let incomplete = termination.is_incomplete();
    let parsed = parse_body(source, start.saturating_add(2), body_end, incomplete);
    let error = if termination == Termination::TooLong {
        Some(SyntaxError {
            code: ReferenceDiagnosticCode::TooLong,
            span: start..reference_end,
            expected: Some(parsed.expected),
        })
    } else {
        match parsed.error {
            Some(error) => Some(error),
            None => match termination {
                Termination::Closed | Termination::TooLong => None,
                Termination::LineBreak | Termination::RangeEnd | Termination::NextOpen => {
                    Some(SyntaxError {
                        code: ReferenceDiagnosticCode::Unclosed,
                        span: start..reference_end,
                        expected: Some(parsed.expected),
                    })
                }
                Termination::Ampersand => Some(SyntaxError {
                    code: ReferenceDiagnosticCode::UnexpectedToken,
                    span: reference_end.saturating_sub(1)..reference_end,
                    expected: Some(parsed.expected),
                }),
            },
        }
    };
    Reference {
        text: source.get(start..reference_end).unwrap_or(""),
        span: start..reference_end,
        braced: true,
        address: parsed.address,
        selector: parsed.selector,
        error,
    }
}

struct ParsedBody<'source> {
    address: Option<Address<'source>>,
    selector: Option<Selector<'source>>,
    error: Option<SyntaxError>,
    expected: ExpectedToken,
}

fn parse_body(source: &str, start: usize, end: usize, incomplete: bool) -> ParsedBody<'_> {
    let mut parser = BodyParser {
        source,
        cursor: start.min(end),
        end,
        incomplete,
        error: None,
        expected: ExpectedToken::Address,
    };
    let address = parser.parse_address();
    let selector = if parser.error.is_none() && parser.peek() == Some(b'#') {
        parser.parse_selector()
    } else {
        None
    };
    ParsedBody {
        address,
        selector,
        error: parser.error,
        expected: parser.expected,
    }
}

struct BodyParser<'source> {
    source: &'source str,
    cursor: usize,
    end: usize,
    incomplete: bool,
    error: Option<SyntaxError>,
    expected: ExpectedToken,
}

impl<'source> BodyParser<'source> {
    fn peek(&self) -> Option<u8> {
        self.byte_at(self.cursor)
    }

    fn missing_at_end(&self) -> bool {
        self.incomplete && self.cursor >= self.end
    }

    fn byte_at(&self, offset: usize) -> Option<u8> {
        if offset < self.end {
            self.source.as_bytes().get(offset).copied()
        } else {
            None
        }
    }

    fn starts_with(&self, text: &str) -> bool {
        let end = self.cursor.saturating_add(text.len());
        end <= self.end && self.source.as_bytes().get(self.cursor..end) == Some(text.as_bytes())
    }

    fn text(&self, span: &Range<usize>) -> &'source str {
        self.source.get(span.clone()).unwrap_or("")
    }

    fn fail(&mut self, code: ReferenceDiagnosticCode, span: Range<usize>, expected: ExpectedToken) {
        if self.error.is_none() {
            self.error = Some(SyntaxError {
                code,
                span,
                expected: Some(expected),
            });
        }
    }

    fn fail_here(&mut self, code: ReferenceDiagnosticCode, expected: ExpectedToken) {
        let span = char_span_within(self.source, self.cursor, self.end);
        self.fail(code, span, expected);
    }

    fn parse_address(&mut self) -> Option<Address<'source>> {
        self.expected = ExpectedToken::Address;
        let Some(byte) = self.peek() else {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::InvalidIdentifier,
                    ExpectedToken::Address,
                );
            }
            return None;
        };
        if self.starts_with(MEDIA_PREFIX) {
            return self.parse_media().map(Address::Media);
        }
        if byte.is_ascii_lowercase() {
            return self.parse_symbol().map(Address::Symbol);
        }
        self.fail_here(
            ReferenceDiagnosticCode::InvalidIdentifier,
            ExpectedToken::Address,
        );
        None
    }

    fn parse_symbol(&mut self) -> Option<SymbolAddress<'source>> {
        self.expected = ExpectedToken::Address;
        let root = self.parse_identifier(IdentifierRole::Root)?;
        let mut members = Vec::new();
        while self.error.is_none() && members.len() < 2 && self.peek() == Some(b'/') {
            self.cursor += 1;
            self.expected = ExpectedToken::Identifier;
            match self.parse_identifier(IdentifierRole::Member) {
                Some(member) => members.push(member),
                None => break,
            }
        }
        self.expected = if members.len() >= 2 {
            ExpectedToken::SelectorOrClosingBrace
        } else {
            ExpectedToken::MemberSeparatorOrSelectorOrClosingBrace
        };
        if self.error.is_none() && self.peek().is_some() && self.peek() != Some(b'#') {
            self.fail_here(ReferenceDiagnosticCode::UnexpectedToken, self.expected);
        }
        Some(SymbolAddress { root, members })
    }

    fn parse_identifier(&mut self, role: IdentifierRole) -> Option<Identifier<'source>> {
        match self.peek() {
            Some(byte) if byte.is_ascii_lowercase() => {}
            Some(_) => {
                self.fail_here(ReferenceDiagnosticCode::InvalidIdentifier, self.expected);
                return None;
            }
            None => {
                if !self.missing_at_end() {
                    self.fail_here(ReferenceDiagnosticCode::InvalidIdentifier, self.expected);
                }
                return None;
            }
        }
        let start = self.cursor;
        while let Some(byte) = self.peek() {
            if is_identifier_continue(byte) {
                self.cursor += 1;
            } else {
                break;
            }
        }
        let span = start..self.cursor;
        let text = self.text(&span);
        if text.len() > MAX_IDENTIFIER_BYTES {
            self.fail(
                ReferenceDiagnosticCode::InvalidIdentifier,
                span.clone(),
                self.expected,
            );
        }
        Some(Identifier { role, text, span })
    }

    fn parse_media(&mut self) -> Option<MediaPath<'source>> {
        let address_start = self.cursor;
        self.cursor += MEDIA_PREFIX.len();
        self.expected = ExpectedToken::MediaRoot;
        let root_start = self.cursor;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_lowercase() {
                self.cursor += 1;
            } else {
                break;
            }
        }
        let root_span = root_start..self.cursor;
        let root = match self.text(&root_span) {
            "imports" => MediaRoot::Imports,
            "outputs" => MediaRoot::Outputs,
            _ => {
                if root_span.is_empty() {
                    if !self.missing_at_end() {
                        self.fail_here(
                            ReferenceDiagnosticCode::InvalidPath,
                            ExpectedToken::MediaRoot,
                        );
                    }
                } else {
                    self.fail(
                        ReferenceDiagnosticCode::InvalidPath,
                        root_span,
                        ExpectedToken::MediaRoot,
                    );
                }
                return None;
            }
        };
        if self.peek() != Some(b'/') {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::InvalidPath,
                    ExpectedToken::MediaSegment,
                );
            }
            return None;
        }
        let mut segments: Vec<MediaSegment<'source>> = Vec::new();
        let mut decoded_path = String::from("media/");
        decoded_path.push_str(root.as_str());
        while self.error.is_none() && self.peek() == Some(b'/') {
            self.cursor += 1;
            self.expected = ExpectedToken::MediaSegment;
            let Some(segment) = self.parse_media_segment() else {
                break;
            };
            decoded_path.push('/');
            decoded_path.push_str(segment.decoded());
            segments.push(segment);
        }
        if self.error.is_none() && self.peek().is_some() && self.peek() != Some(b'#') {
            self.fail_here(
                ReferenceDiagnosticCode::UnexpectedToken,
                ExpectedToken::PathSeparatorOrSelectorOrClosingBrace,
            );
        }
        let path_span = root_start..self.cursor;
        Some(MediaPath {
            root,
            root_span,
            raw_path: self.text(&path_span),
            path_span,
            span: address_start..self.cursor,
            segments,
            decoded_path,
        })
    }

    fn parse_media_segment(&mut self) -> Option<MediaSegment<'source>> {
        let start = self.cursor;
        let mut escaped = false;
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                escaped = true;
                let mut escape_end = self.cursor.saturating_add(1);
                let mut digits = 0;
                while digits < 2 {
                    match self.byte_at(escape_end) {
                        Some(next) if next.is_ascii_alphanumeric() => {
                            escape_end += 1;
                            digits += 1;
                        }
                        Some(_) | None => break,
                    }
                }
                let valid = digits == 2
                    && self
                        .byte_at(self.cursor + 1)
                        .is_some_and(|byte| byte.is_ascii_hexdigit())
                    && self
                        .byte_at(self.cursor + 2)
                        .is_some_and(|byte| byte.is_ascii_hexdigit());
                if !valid {
                    self.fail(
                        ReferenceDiagnosticCode::InvalidPathEscape,
                        self.cursor..escape_end,
                        ExpectedToken::EscapeHexDigit,
                    );
                    return None;
                }
                self.cursor += 3;
            } else if is_unreserved(byte) {
                self.cursor += 1;
            } else {
                break;
            }
        }
        if self.cursor == start {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::InvalidPath,
                    ExpectedToken::MediaSegment,
                );
            }
            return None;
        }
        let span = start..self.cursor;
        let raw = self.text(&span);
        let decoded = if escaped {
            match decode_percent_encoded(raw) {
                Some(decoded) => Cow::Owned(decoded),
                None => {
                    self.fail(
                        ReferenceDiagnosticCode::InvalidPath,
                        span,
                        ExpectedToken::MediaSegment,
                    );
                    return None;
                }
            }
        } else {
            Cow::Borrowed(raw)
        };
        if !valid_decoded_segment(&decoded) {
            self.fail(
                ReferenceDiagnosticCode::InvalidPath,
                span.clone(),
                ExpectedToken::MediaSegment,
            );
            return None;
        }
        Some(MediaSegment { raw, decoded, span })
    }

    fn parse_selector(&mut self) -> Option<Selector<'source>> {
        self.cursor += 1;
        self.expected = ExpectedToken::SelectorName;
        if self.peek().is_none() {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::UnexpectedToken,
                    ExpectedToken::SelectorName,
                );
            }
            return None;
        }
        if self.starts_with("at=") {
            return self.parse_selector_argument(SelectorArgument::Ratio, 3);
        }
        if self.starts_with("t=") {
            return self.parse_selector_argument(SelectorArgument::Time, 2);
        }
        if self.starts_with("f=") {
            return self.parse_selector_argument(SelectorArgument::Frame, 2);
        }
        let start = self.cursor;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_lowercase() {
                self.cursor += 1;
            } else {
                break;
            }
        }
        if self.cursor == start {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::UnexpectedToken,
                    ExpectedToken::SelectorName,
                );
            }
            return None;
        }
        let keyword_span = start..self.cursor;
        let text = self.text(&keyword_span);
        let value = match text {
            "name" => SelectorValue::Name,
            "summary" => SelectorValue::Summary,
            "desc" => SelectorValue::Desc,
            "anchor" => SelectorValue::Anchor,
            "image" => SelectorValue::Image,
            "output" => SelectorValue::Output,
            "first" => SelectorValue::First,
            "last" => SelectorValue::Last,
            _ => SelectorValue::Unknown,
        };
        let selector = Selector {
            value,
            text,
            keyword_span: keyword_span.clone(),
            argument_span: None,
        };
        if value == SelectorValue::Unknown {
            self.fail(
                ReferenceDiagnosticCode::UnknownSelector,
                keyword_span,
                ExpectedToken::ClosingBrace,
            );
        }
        self.finish_selector(selector)
    }

    fn parse_selector_argument(
        &mut self,
        argument: SelectorArgument,
        keyword_length: usize,
    ) -> Option<Selector<'source>> {
        let keyword_span = self.cursor..self.cursor.saturating_add(keyword_length);
        self.cursor = self.cursor.saturating_add(keyword_length);
        self.expected = ExpectedToken::SelectorArgument;
        let start = self.cursor;
        while let Some(byte) = self.peek() {
            let part = byte.is_ascii_digit()
                || byte == b'.'
                || byte == b':'
                || byte.is_ascii_lowercase()
                || (argument == SelectorArgument::Ratio && byte == b'%');
            if !part {
                break;
            }
            self.cursor += 1;
        }
        if self.cursor == start {
            if !self.missing_at_end() {
                self.fail_here(
                    ReferenceDiagnosticCode::InvalidArgument,
                    ExpectedToken::SelectorArgument,
                );
            }
            return None;
        }
        let argument_span = start..self.cursor;
        let text = self.text(&argument_span);
        let parsed = match argument {
            SelectorArgument::Time => parse_time_literal_at(text, start).map(SelectorValue::Time),
            SelectorArgument::Frame => parse_frame_literal(text, start).map(SelectorValue::Frame),
            SelectorArgument::Ratio => parse_ratio_literal(text, start).map(SelectorValue::Ratio),
        };
        let value = match parsed {
            Ok(value) => value,
            Err(failure) => {
                self.fail(failure.code, failure.span, failure.expected);
                return None;
            }
        };
        let selector = Selector {
            value,
            text: self.text(&(keyword_span.start..self.cursor)),
            keyword_span,
            argument_span: Some(argument_span),
        };
        self.finish_selector(selector)
    }

    fn finish_selector(&mut self, selector: Selector<'source>) -> Option<Selector<'source>> {
        self.expected = ExpectedToken::ClosingBrace;
        if self.error.is_none() && self.peek().is_some() {
            self.fail_here(
                ReferenceDiagnosticCode::UnexpectedToken,
                ExpectedToken::ClosingBrace,
            );
        }
        Some(selector)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SelectorArgument {
    Time,
    Frame,
    Ratio,
}

struct LiteralFailure {
    code: ReferenceDiagnosticCode,
    span: Range<usize>,
    expected: ExpectedToken,
}

fn parse_time_literal_at(text: &str, start: usize) -> Result<TimeMilliseconds, LiteralFailure> {
    let bytes = text.as_bytes();
    let length = bytes.len();
    let whole = start..start.saturating_add(length);
    let mut index = 0;
    let (integer, integer_span, integer_overflow) = accumulate_decimal(bytes, &mut index);
    let integer_span =
        start.saturating_add(integer_span.start)..start.saturating_add(integer_span.end);
    if integer_span.is_empty() {
        return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
    }
    if integer_overflow {
        return Err(overflow_literal(integer_span));
    }
    match bytes.get(index).copied() {
        Some(b'm') => {
            if bytes.get(index + 1).copied() != Some(b's') || index + 2 != length {
                return Err(invalid_literal(whole, ExpectedToken::TimeUnit));
            }
            Ok(TimeMilliseconds::new(integer))
        }
        Some(b's') => {
            if index + 1 != length {
                return Err(invalid_literal(whole, ExpectedToken::TimeUnit));
            }
            integer
                .checked_mul(1000)
                .map(TimeMilliseconds::new)
                .ok_or_else(|| overflow_literal(whole))
        }
        Some(b'.') => {
            index += 1;
            let fraction_start = index;
            let (fraction, _, fraction_overflow) = accumulate_decimal(bytes, &mut index);
            let digit_count = index.saturating_sub(fraction_start);
            if fraction_overflow || digit_count == 0 || digit_count > 3 {
                return Err(invalid_literal(whole, ExpectedToken::TimeUnit));
            }
            if bytes.get(index).copied() != Some(b's') || index + 1 != length {
                return Err(invalid_literal(whole, ExpectedToken::TimeUnit));
            }
            let scale = if digit_count == 1 {
                100
            } else if digit_count == 2 {
                10
            } else {
                1
            };
            let fraction_ms = fraction * scale;
            let seconds_ms = integer
                .checked_mul(1000)
                .ok_or_else(|| overflow_literal(whole.clone()))?;
            seconds_ms
                .checked_add(fraction_ms)
                .map(TimeMilliseconds::new)
                .ok_or_else(|| overflow_literal(whole))
        }
        Some(b':') => {
            index += 1;
            let seconds_start = index;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
            let seconds_digits = index.saturating_sub(seconds_start);
            if seconds_digits != 2 {
                return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
            }
            let seconds = small_decimal(bytes.get(seconds_start..index).unwrap_or_default());
            if seconds >= 60 {
                return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
            }
            let mut total = integer
                .checked_mul(60_000)
                .ok_or_else(|| overflow_literal(whole.clone()))?;
            total = total
                .checked_add(seconds.saturating_mul(1000))
                .ok_or_else(|| overflow_literal(whole.clone()))?;
            if bytes.get(index).copied() == Some(b'.') {
                index += 1;
                let fraction_start = index;
                let (fraction, _, fraction_overflow) = accumulate_decimal(bytes, &mut index);
                let digit_count = index.saturating_sub(fraction_start);
                if fraction_overflow || digit_count == 0 || digit_count > 3 {
                    return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
                }
                let scale = if digit_count == 1 {
                    100
                } else if digit_count == 2 {
                    10
                } else {
                    1
                };
                total = total
                    .checked_add(fraction * scale)
                    .ok_or_else(|| overflow_literal(whole.clone()))?;
            }
            if index != length {
                return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
            }
            Ok(TimeMilliseconds::new(total))
        }
        Some(_) | None => Err(invalid_literal(whole, ExpectedToken::TimeUnit)),
    }
}

fn parse_frame_literal(text: &str, start: usize) -> Result<FrameIndex, LiteralFailure> {
    let bytes = text.as_bytes();
    let whole = start..start.saturating_add(bytes.len());
    if bytes.is_empty() || bytes.iter().any(|byte| !byte.is_ascii_digit()) {
        return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
    }
    let mut index = 0;
    let (value, _, overflow) = accumulate_decimal(bytes, &mut index);
    if overflow {
        return Err(overflow_literal(whole));
    }
    Ok(FrameIndex::new(value))
}

fn parse_ratio_literal(text: &str, start: usize) -> Result<RatioBasisPoints, LiteralFailure> {
    let bytes = text.as_bytes();
    let whole = start..start.saturating_add(bytes.len());
    if bytes.last().copied() == Some(b'%') {
        let number = text.get(..bytes.len().saturating_sub(1)).unwrap_or("");
        let mut parts = number.splitn(2, '.');
        let integer_text = parts.next().unwrap_or("");
        let fraction_text = parts.next();
        if integer_text.is_empty()
            || !integer_text.bytes().all(|byte| byte.is_ascii_digit())
            || integer_text.len() > 3
        {
            return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
        }
        let integer = small_decimal(integer_text.as_bytes());
        if integer > 100 {
            return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
        }
        let fraction = match fraction_text {
            Some(fraction) => {
                if fraction.is_empty()
                    || fraction.len() > 2
                    || !fraction.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
                }
                let value = small_decimal(fraction.as_bytes());
                if fraction.len() == 1 { value * 10 } else { value }
            }
            None => 0,
        };
        let basis_points = integer * 100 + fraction;
        if basis_points > 10_000 {
            return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
        }
        return Ok(RatioBasisPoints::new(basis_points));
    }
    let mut index = 0;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    let integer = match text.get(..index).unwrap_or("") {
        "0" => 0,
        "1" => 1,
        _ => return Err(invalid_literal(whole, ExpectedToken::SelectorArgument)),
    };
    if index == bytes.len() {
        return Ok(RatioBasisPoints::new(integer * 10_000));
    }
    if bytes.get(index).copied() != Some(b'.') {
        return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
    }
    index += 1;
    let fraction_start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    let digit_count = index.saturating_sub(fraction_start);
    if digit_count == 0 || digit_count > 4 || index != bytes.len() {
        return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
    }
    let fraction = small_decimal(bytes.get(fraction_start..index).unwrap_or_default());
    if integer == 1 && fraction != 0 {
        return Err(invalid_literal(whole, ExpectedToken::SelectorArgument));
    }
    let scale = match digit_count {
        1 => 1000,
        2 => 100,
        3 => 10,
        _ => 1,
    };
    Ok(RatioBasisPoints::new(
        integer * 10_000 + fraction.saturating_mul(scale),
    ))
}

fn invalid_literal(span: Range<usize>, expected: ExpectedToken) -> LiteralFailure {
    LiteralFailure {
        code: ReferenceDiagnosticCode::InvalidArgument,
        span,
        expected,
    }
}

fn overflow_literal(span: Range<usize>) -> LiteralFailure {
    LiteralFailure {
        code: ReferenceDiagnosticCode::NumericOverflow,
        span,
        expected: ExpectedToken::SelectorArgument,
    }
}

fn accumulate_decimal(bytes: &[u8], index: &mut usize) -> (u64, Range<usize>, bool) {
    let start = *index;
    let mut value: u64 = 0;
    let mut overflowed = false;
    while let Some(byte) = bytes.get(*index).copied() {
        if !byte.is_ascii_digit() {
            break;
        }
        if !overflowed {
            let digit = u64::from(byte - b'0');
            match value
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
            {
                Some(next) => value = next,
                None => overflowed = true,
            }
        }
        *index += 1;
    }
    (value, start..*index, overflowed)
}

fn small_decimal(bytes: &[u8]) -> u64 {
    let mut value = 0;
    for byte in bytes {
        value = value * 10 + u64::from(byte.saturating_sub(b'0'));
    }
    value
}

fn ratio_text(value: RatioBasisPoints) -> String {
    let points = value.get();
    if points == 0 {
        return "0".to_owned();
    }
    if points == 10_000 {
        return "1".to_owned();
    }
    let scaled = format!("{points:04}");
    format!("0.{}", scaled.trim_end_matches('0'))
}

fn is_identifier_continue(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
}

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
}

fn decode_percent_encoded(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes.get(index).copied()?;
        if byte == b'%' {
            let high = hex_value(bytes.get(index + 1).copied()?)?;
            let low = hex_value(bytes.get(index + 2).copied()?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn valid_decoded_segment(segment: &str) -> bool {
    if segment.is_empty() || segment == "." || segment == ".." {
        return false;
    }
    if segment.contains('/') || segment.contains('\\') || segment.contains(':') {
        return false;
    }
    if segment.chars().any(char::is_control) {
        return false;
    }
    !is_reserved_platform_name(segment)
}

fn is_reserved_platform_name(segment: &str) -> bool {
    if segment.ends_with('.') || segment.ends_with(' ') {
        return true;
    }
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && bytes
            .get(3)
            .is_some_and(|byte| byte.is_ascii_digit() && *byte != b'0')
}

pub(crate) fn push_encoded_segment(output: &mut String, segment: &str) {
    for byte in segment.bytes() {
        if is_unreserved(byte) {
            output.push(char::from(byte));
        } else {
            push_percent_escape(output, byte);
        }
    }
}

fn push_percent_escape(output: &mut String, byte: u8) {
    output.push('%');
    if let Some(digit) = HEX_DIGITS.get(usize::from(byte >> 4)) {
        output.push(char::from(*digit));
    }
    if let Some(digit) = HEX_DIGITS.get(usize::from(byte & 0x0F)) {
        output.push(char::from(*digit));
    }
}

fn char_span_within(source: &str, offset: usize, end: usize) -> Range<usize> {
    let end = end.min(source.len());
    if offset >= end {
        return offset..offset;
    }
    let length = source
        .get(offset..)
        .and_then(|text| text.chars().next())
        .map_or(1, char::len_utf8);
    offset..offset.saturating_add(length).min(end)
}

fn align_char_boundary(source: &str, offset: usize) -> usize {
    let mut aligned = offset.min(source.len());
    while aligned > 0 && !source.is_char_boundary(aligned) {
        aligned -= 1;
    }
    aligned
}
