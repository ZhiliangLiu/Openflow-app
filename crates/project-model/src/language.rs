use crate::compiler::{SelectorLabel, resolve};
use crate::contracts::{
    Diagnostic, DiagnosticCode, MediaType, SemanticSnapshot, Severity, SourceLocation,
    SymbolCategory, SymbolId, Target, TextEdit, Usage, parse_id, selector_text,
};
use crate::graph::Freshness;
use crate::schema;
use crate::schema::normalize_search_text;
use crate::syntax::SelectorValue;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use pinyin::ToPinyin;
use std::collections::BTreeMap;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchForms {
    pub(crate) normalized_name: String,
    pub(crate) normalized_aliases: Vec<String>,
    pub(crate) pinyin: String,
    pub(crate) initials: String,
    pub(crate) id: String,
    pub(crate) ascii_present: u128,
}

impl SearchForms {
    pub fn new(name: &str, aliases: &[String], id: &SymbolId) -> Self {
        Self::from_parts(name, aliases, id.as_str())
    }

    pub(crate) fn from_parts(name: &str, aliases: &[String], id: &str) -> Self {
        let normalized_name = schema::normalize_search_text(name);
        let normalized_aliases = aliases
            .iter()
            .map(|alias| schema::normalize_search_text(alias))
            .collect::<Vec<_>>();
        let pinyin = pinyin_forms(name);
        let mut ascii_present = ascii_presence(&normalized_name);
        for alias in &normalized_aliases {
            ascii_present |= ascii_presence(alias);
        }
        ascii_present |= ascii_presence(&pinyin.0);
        ascii_present |= ascii_presence(&pinyin.1);
        ascii_present |= ascii_presence(id);
        Self {
            normalized_name,
            normalized_aliases,
            pinyin: pinyin.0,
            initials: pinyin.1,
            id: id.to_owned(),
            ascii_present,
        }
    }

    pub(crate) fn covers_ascii(&self, mask: u128) -> bool {
        self.ascii_present & mask == mask
    }

    pub fn normalized_name(&self) -> &str {
        &self.normalized_name
    }

    pub fn aliases(&self) -> &[String] {
        &self.normalized_aliases
    }

    pub fn pinyin(&self) -> &str {
        &self.pinyin
    }

    pub fn initials(&self) -> &str {
        &self.initials
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

fn ascii_presence(text: &str) -> u128 {
    let mut mask = 0u128;
    for byte in text.bytes() {
        if byte.is_ascii() {
            mask |= 1u128 << byte;
        }
    }
    mask
}

fn pinyin_forms(name: &str) -> (String, String) {
    let mut full = String::new();
    let mut initials = String::new();
    for character in name.nfc() {
        if let Some(pinyin) = character.to_pinyin() {
            full.push_str(pinyin.plain());
            if let Some(first) = pinyin.plain().chars().next() {
                initials.push(first);
            }
        } else if character.is_ascii_alphanumeric() {
            let lower = character.to_ascii_lowercase();
            full.push(lower);
            initials.push(lower);
        }
    }
    (full, initials)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionQuery<'source> {
    pub(crate) source: &'source str,
    pub(crate) cursor_byte: usize,
    pub(crate) limit: usize,
}

impl<'source> CompletionQuery<'source> {
    pub fn new(source: &'source str, cursor_byte: usize, limit: usize) -> Self {
        Self {
            source,
            cursor_byte,
            limit,
        }
    }

    pub fn source(&self) -> &'source str {
        self.source
    }

    pub fn cursor_byte(&self) -> usize {
        self.cursor_byte
    }

    pub fn limit(&self) -> usize {
        self.limit
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CompletionMatch {
    pub(crate) name: bool,
    pub(crate) alias: bool,
    pub(crate) pinyin: bool,
    pub(crate) initials: bool,
    pub(crate) id: bool,
}

impl CompletionMatch {
    pub fn name(&self) -> bool {
        self.name
    }

    pub fn alias(&self) -> bool {
        self.alias
    }

    pub fn pinyin(&self) -> bool {
        self.pinyin
    }

    pub fn initials(&self) -> bool {
        self.initials
    }

    pub fn id(&self) -> bool {
        self.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompletionItem {
    pub(crate) insertion_range: Range<usize>,
    pub(crate) canonical_address: String,
    pub(crate) insert_text: String,
    pub(crate) label: String,
    pub(crate) category: SymbolCategory,
    pub(crate) matched: CompletionMatch,
    pub(crate) preview: String,
    pub(crate) score: u32,
}

impl CompletionItem {
    pub fn insertion_range(&self) -> &Range<usize> {
        &self.insertion_range
    }

    pub fn canonical_address(&self) -> &str {
        &self.canonical_address
    }

    pub fn insert_text(&self) -> &str {
        &self.insert_text
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn category(&self) -> SymbolCategory {
        self.category
    }

    pub fn matched(&self) -> CompletionMatch {
        self.matched
    }

    pub fn preview(&self) -> &str {
        &self.preview
    }

    pub fn score(&self) -> u32 {
        self.score
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HoverData {
    pub(crate) display_path: String,
    pub(crate) address: String,
    pub(crate) category: SymbolCategory,
    pub(crate) selector: Option<SelectorLabel>,
    pub(crate) summary: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) media_path: Option<String>,
    pub(crate) media_type: Option<MediaType>,
    pub(crate) freshness: Option<Freshness>,
    pub(crate) definition: SourceLocation,
}

impl HoverData {
    pub fn display_path(&self) -> &str {
        &self.display_path
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn category(&self) -> SymbolCategory {
        self.category
    }

    pub fn selector(&self) -> Option<SelectorLabel> {
        self.selector
    }

    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn media_path(&self) -> Option<&str> {
        self.media_path.as_deref()
    }

    pub fn media_type(&self) -> Option<MediaType> {
        self.media_type
    }

    pub fn freshness(&self) -> Option<Freshness> {
        self.freshness
    }

    pub fn definition(&self) -> &SourceLocation {
        &self.definition
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RepairAction {
    RetargetMember { from: SymbolId, to: SymbolId },
    AddressSection { anchor: SymbolId },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Repair {
    pub(crate) action: RepairAction,
    pub(crate) edits: Vec<FileTextEdits>,
}

impl Repair {
    pub fn action(&self) -> RepairAction {
        self.action.clone()
    }

    pub fn edits(&self) -> &[FileTextEdits] {
        &self.edits
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionContext {
    body: String,
    range: Range<usize>,
}

impl CompletionContext {
    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }
}

pub fn completion_context(source: &str, cursor: usize) -> Option<CompletionContext> {
    let context = ReferenceContext::at(source, cursor)?;
    let range = context.reference_start..context.insertion_end;
    let body = context.body;
    Some(CompletionContext { body, range })
}

pub fn complete(snapshot: &SemanticSnapshot, query: CompletionQuery<'_>) -> Vec<CompletionItem> {
    let Some(context) = ReferenceContext::at(query.source, query.cursor_byte) else {
        return Vec::new();
    };
    if context.body.contains('#') {
        return complete_selector(snapshot, &context, query.limit);
    }
    complete_path(snapshot, &context, query.limit)
}

struct ReferenceContext {
    reference_start: usize,
    body: String,
    insertion_end: usize,
}

impl ReferenceContext {
    fn at(source: &str, cursor: usize) -> Option<Self> {
        if cursor > source.len() || !source.is_char_boundary(cursor) {
            return None;
        }
        let before = &source[..cursor];
        let mut reference_start = None;
        let mut search_end = before.len();
        while let Some(found) = before[..search_end].rfind("@{") {
            if found > 0 && before.as_bytes().get(found - 1) == Some(&b'\\') {
                search_end = found;
                continue;
            }
            let after = &before[found + 2..];
            if !after.contains('\n') && !after.contains('}') {
                reference_start = Some((found, found + 2));
                break;
            }
            search_end = found;
        }
        let (reference_start, body_start) = match reference_start {
            Some(found) => found,
            None => {
                let line_start = before.rfind('\n').map_or(0, |offset| offset + 1);
                let line_before = &before[line_start..];
                let at_in_line = line_before.rfind('@')?;
                let at = line_start + at_in_line;
                if at > 0
                    && let Some(&previous) = before.as_bytes().get(at - 1)
                    && (previous == b'\\' || previous.is_ascii_alphanumeric() || previous == b'_')
                {
                    return None;
                }
                let after_at = &before[at + 1..];
                if after_at
                    .chars()
                    .any(|character| character.is_whitespace() || character == '}')
                {
                    return None;
                }
                (at, at + 1)
            }
        };
        let body = source.get(body_start..cursor)?.to_owned();
        let tail = &source[cursor..];
        let insertion_end = match tail.find(['}', '\n']) {
            Some(offset) if tail.as_bytes().get(offset) == Some(&b'}') => cursor + offset + 1,
            Some(_) | None => cursor,
        };
        Some(Self {
            reference_start,
            body,
            insertion_end,
        })
    }
}

fn complete_selector(
    snapshot: &SemanticSnapshot,
    context: &ReferenceContext,
    limit: usize,
) -> Vec<CompletionItem> {
    let Some((address, selector_prefix)) = context.body.split_once('#') else {
        return Vec::new();
    };
    let Ok(target) = Target::parse(address) else {
        return Vec::new();
    };
    let Ok(resolved) = resolve(snapshot, &target) else {
        return Vec::new();
    };
    let media_is_video = resolved.category() == SymbolCategory::Media
        && resolved
            .media()
            .is_some_and(|media| media.media_type().is_video());
    let generation_is_video = resolved.category() == SymbolCategory::GenerationNode
        && resolved.generation_kind() == Some(crate::schema::GenerationKind::Video);
    let mut selectors = Vec::new();
    match resolved.category() {
        SymbolCategory::Entity => selectors.extend([
            SelectorValue::Name,
            SelectorValue::Summary,
            SelectorValue::Desc,
            SelectorValue::Image,
        ]),
        SymbolCategory::Variant => selectors.extend([
            SelectorValue::Name,
            SelectorValue::Desc,
            SelectorValue::Image,
        ]),
        SymbolCategory::Media => {
            if media_is_video {
                selectors.push(SelectorValue::First);
                selectors.push(SelectorValue::Last);
            }
            selectors.push(SelectorValue::Name);
            if resolved
                .media()
                .is_some_and(|media| media.media_type().is_image() || media.media_type().is_video())
            {
                selectors.push(SelectorValue::Image);
            }
        }
        SymbolCategory::GenerationNode => {
            let generation_kind = resolved.generation_kind();
            if generation_kind == Some(crate::schema::GenerationKind::Video) {
                selectors.push(SelectorValue::First);
                selectors.push(SelectorValue::Last);
            }
            selectors.push(SelectorValue::Name);
            selectors.push(SelectorValue::Output);
            if generation_kind == Some(crate::schema::GenerationKind::Image)
                || generation_kind == Some(crate::schema::GenerationKind::Video)
            {
                selectors.push(SelectorValue::Image);
            }
        }
        SymbolCategory::Document => {
            selectors.push(SelectorValue::Name);
            selectors.push(SelectorValue::Summary);
        }
        SymbolCategory::Section | SymbolCategory::TimeMarker => {
            selectors.push(SelectorValue::Name);
        }
        SymbolCategory::Project => {}
    }
    let mut candidates = selectors
        .into_iter()
        .filter(|selector| !matches!(selector, SelectorValue::Unknown))
        .filter(|selector| selector_text(*selector).starts_with(selector_prefix))
        .map(|selector| {
            let text = selector_text(selector);
            (
                format!("{address}#{text}"),
                format!("@{{{address}#{text}}}"),
                format!("#{text}"),
            )
        })
        .collect::<Vec<_>>();
    if media_is_video || generation_is_video {
        for template in ["t=", "f=", "at="] {
            if template.starts_with(selector_prefix) {
                candidates.push((
                    format!("{address}#{template}"),
                    format!("@{{{address}#{template}"),
                    format!("#{template}"),
                ));
            }
        }
        if selector_prefix.starts_with("t=")
            || selector_prefix.starts_with("f=")
            || selector_prefix.starts_with("at=")
        {
            let source = format!("{address}#{selector_prefix}");
            let reference = crate::syntax::parse_address(&source);
            if reference.error().is_none()
                && let Some(selector) = reference.selector()
            {
                candidates.push((
                    format!("{address}#{}", selector.canonical()),
                    format!("@{{{address}#{selector_prefix}}}"),
                    format!("#{selector_prefix}"),
                ));
            }
        }
    }
    candidates
        .into_iter()
        .take(limit)
        .enumerate()
        .map(
            |(index, (canonical_address, insert_text, label))| CompletionItem {
                insertion_range: context.reference_start..context.insertion_end,
                canonical_address,
                insert_text,
                label,
                category: resolved.category(),
                matched: CompletionMatch::default(),
                preview: String::new(),
                score: u32::MAX - index as u32,
            },
        )
        .collect()
}

fn complete_path(
    snapshot: &SemanticSnapshot,
    context: &ReferenceContext,
    limit: usize,
) -> Vec<CompletionItem> {
    let body = context.body.as_str();
    let (parent, prefix) = match body.rsplit_once('/') {
        Some((parent, prefix)) => (parent, prefix),
        None => ("", body),
    };
    let parent_address = if parent.is_empty() {
        None
    } else {
        let Ok(target) = Target::parse(parent) else {
            return Vec::new();
        };
        match resolve(snapshot, &target) {
            Ok(resolved) => Some(resolved.address().to_owned()),
            Err(_) => return Vec::new(),
        }
    };
    let normalized_prefix = normalize_search_text(prefix);
    let top_level = parent_address.is_none();
    let candidates = match &parent_address {
        Some(parent_address) => snapshot
            .children_of(parent_address)
            .unwrap_or_default()
            .iter()
            .filter_map(|address| snapshot.row(address))
            .collect::<Vec<_>>(),
        None if normalized_prefix.is_empty() => snapshot.root_symbols().collect::<Vec<_>>(),
        None => {
            let mut candidates = snapshot.root_symbols().collect::<Vec<_>>();
            let has_project_root = candidates
                .iter()
                .any(|row| row.category() == SymbolCategory::Project);
            candidates.extend(snapshot.symbols().filter(|row| {
                row.address().contains('/')
                    && !(has_project_root && row.category() == SymbolCategory::Project)
            }));
            candidates
        }
    };
    if normalized_prefix.is_empty() {
        let mut candidates = candidates;
        candidates.sort_by(|left, right| left.display_name().cmp(right.display_name()));
        candidates.truncate(limit);
        return candidates
            .into_iter()
            .map(|row| completion_item(row, context, 0, CompletionMatch::default()))
            .collect();
    }
    let prefix_bytes = u32::try_from(normalized_prefix.len()).unwrap_or(u32::MAX);
    let mut prefix_matches: Vec<(u32, &crate::contracts::SymbolRow, CompletionMatch)> = Vec::new();
    for row in &candidates {
        let forms = row.search();
        let mut matched = CompletionMatch::default();
        let mut score = 0u32;
        let base_score = if top_level && row.address().contains('/') {
            350
        } else {
            500
        };
        let mut check = |text: &str, flag: &mut bool| {
            if text.starts_with(normalized_prefix.as_str()) {
                *flag = true;
                score = score.max(base_score + prefix_bytes);
            }
        };
        check(&forms.normalized_name, &mut matched.name);
        for alias in &forms.normalized_aliases {
            check(alias, &mut matched.alias);
        }
        check(&forms.pinyin, &mut matched.pinyin);
        check(&forms.initials, &mut matched.initials);
        check(&forms.id, &mut matched.id);
        if score > 0 {
            prefix_matches.push((score, row, matched));
        }
    }
    if !prefix_matches.is_empty() {
        prefix_matches.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.display_name().cmp(right.1.display_name()))
        });
        prefix_matches.truncate(limit);
        return prefix_matches
            .into_iter()
            .map(|(score, row, matched)| completion_item(row, context, score, matched))
            .collect();
    }
    let needle_mask = ascii_presence(&normalized_prefix);
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut haystack_buffer = Vec::new();
    let mut needle_buffer = Vec::new();
    let needle = Utf32Str::new(&normalized_prefix, &mut needle_buffer);
    let mut scored: Vec<(u32, &crate::contracts::SymbolRow, CompletionMatch)> = Vec::new();
    for row in &candidates {
        if !row.search().covers_ascii(needle_mask) {
            continue;
        }
        let (score, matched) = match_search(
            row.search(),
            needle,
            &mut matcher,
            &mut haystack_buffer,
            &normalized_prefix,
        );
        if let Some(score) = score {
            let score = if top_level && !row.address().contains('/') {
                score.saturating_add(150)
            } else {
                score
            };
            scored.push((score, row, matched));
        }
    }
    scored.sort_by(|left, right| {
        let left_nested = top_level && left.1.address().contains('/');
        let right_nested = top_level && right.1.address().contains('/');
        left_nested
            .cmp(&right_nested)
            .then_with(|| right.0.cmp(&left.0))
            .then_with(|| left.1.display_name().cmp(right.1.display_name()))
    });
    scored.truncate(limit);
    scored
        .into_iter()
        .map(|(score, row, matched)| completion_item(row, context, score, matched))
        .collect()
}

fn completion_item(
    row: &crate::contracts::SymbolRow,
    context: &ReferenceContext,
    score: u32,
    matched: CompletionMatch,
) -> CompletionItem {
    let preview = row
        .summary()
        .or_else(|| row.description())
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect::<String>();
    CompletionItem {
        insertion_range: context.reference_start..context.insertion_end,
        canonical_address: row.address().to_owned(),
        insert_text: format!("@{{{}}}", row.address()),
        label: row.display_name().to_owned(),
        category: row.category(),
        matched,
        preview,
        score,
    }
}

fn match_search(
    forms: &SearchForms,
    needle: Utf32Str<'_>,
    matcher: &mut Matcher,
    haystack_buffer: &mut Vec<char>,
    prefix: &str,
) -> (Option<u32>, CompletionMatch) {
    let mut matched = CompletionMatch::default();
    let mut best: Option<u32> = None;
    let mut consider = |text: &str, flag: &mut bool, best: &mut Option<u32>| {
        if text.is_empty() {
            return;
        }
        if let Some(score) = matcher.fuzzy_match(Utf32Str::new(text, haystack_buffer), needle) {
            *flag = true;
            let bonus = if text.starts_with(prefix) {
                500
            } else if text
                .split(['-', ' ', '_'])
                .any(|word| word.starts_with(prefix))
            {
                250
            } else {
                0
            };
            *best = Some(best.unwrap_or(0).max(u32::from(score) + bonus));
        }
    };
    consider(&forms.normalized_name, &mut matched.name, &mut best);
    for alias in &forms.normalized_aliases {
        consider(alias, &mut matched.alias, &mut best);
    }
    consider(&forms.pinyin, &mut matched.pinyin, &mut best);
    consider(&forms.initials, &mut matched.initials, &mut best);
    consider(&forms.id, &mut matched.id, &mut best);
    (best, matched)
}

pub fn hover(snapshot: &SemanticSnapshot, target: &Target) -> Result<HoverData, Diagnostic> {
    let resolved = resolve(snapshot, target)?;
    let freshness = if resolved.category() == SymbolCategory::GenerationNode {
        resolved
            .source_symbol()
            .and_then(|node| snapshot.freshness(node))
    } else {
        None
    };
    Ok(HoverData {
        display_path: resolved.display_path().to_owned(),
        address: resolved.target().as_str().to_owned(),
        category: resolved.category(),
        selector: resolved.selector_label(),
        summary: resolved.summary().map(str::to_owned),
        description: resolved.description().map(str::to_owned),
        media_path: resolved.media().map(|media| media.path().to_owned()),
        media_type: resolved.media().map(|media| media.media_type()),
        freshness,
        definition: resolved.definition().clone(),
    })
}

pub fn definition(
    snapshot: &SemanticSnapshot,
    target: &Target,
) -> Result<SourceLocation, Diagnostic> {
    let resolved = resolve(snapshot, target)?;
    Ok(resolved.definition().clone())
}

pub fn code_actions(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair> {
    let mut repairs = member_retarget_repairs(snapshot, diagnostic);
    repairs.extend(address_section_repairs(snapshot, diagnostic));
    repairs
}

fn member_retarget_repairs(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair> {
    if diagnostic.code() != DiagnosticCode::new("project_model.ref.member_missing") {
        return Vec::new();
    }
    let range = diagnostic.range().clone();
    let mut repairs = Vec::new();
    for (path, usages) in snapshot.raw_usages.iter() {
        if !snapshot.files.get(path).is_some_and(|file| file.valid) {
            continue;
        }
        for usage in usages {
            let offender = usage
                .segments
                .members
                .iter()
                .any(|member_range| member_range == &range);
            if !offender {
                continue;
            }
            let Some(parent_address) = raw_parent_address(&usage.target) else {
                continue;
            };
            let Some(text) = snapshot.text(path) else {
                continue;
            };
            let Some(typed) = text.get(range.clone()) else {
                continue;
            };
            let mut best: Option<(u32, SymbolId)> = None;
            for child in snapshot.symbols() {
                if !snapshot
                    .files
                    .get(child.file())
                    .is_some_and(|file| file.valid)
                {
                    continue;
                }
                if !child.address().starts_with(&format!("{parent_address}/"))
                    || child
                        .address()
                        .get(parent_address.len()..)
                        .map_or(0, |rest| rest.matches('/').count())
                        != 1
                {
                    continue;
                }
                let score = similarity(&child.search().normalized_name, typed)
                    .max(similarity(child.search().id(), typed))
                    .max(similarity(&child.display_name().to_lowercase(), typed));
                if score > 0 && best.as_ref().is_none_or(|(best, _)| score > *best) {
                    best = Some((
                        score,
                        child
                            .members()
                            .last()
                            .cloned()
                            .unwrap_or_else(|| child.root().clone()),
                    ));
                }
            }
            let Some((_, to)) = best else {
                continue;
            };
            let from = usage
                .target
                .members()
                .last()
                .cloned()
                .or_else(|| usage.target.root().cloned())
                .unwrap_or_else(|| SymbolId::from_valid("unknown".to_owned()));
            let revision = snapshot
                .files
                .get(path)
                .map(|file| file.revision.clone())
                .unwrap_or_default();
            let edits = vec![FileTextEdits {
                path: path.clone(),
                revision,
                edits: vec![TextEdit::new(range.clone(), to.as_str())],
            }];
            repairs.push(Repair {
                action: RepairAction::RetargetMember { from, to },
                edits,
            });
        }
    }
    repairs
}

fn address_section_repairs(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair> {
    if diagnostic.code() != DiagnosticCode::new("project_model.ref.member_missing") {
        return Vec::new();
    }
    let range = diagnostic.range().clone();
    let mut repairs = Vec::new();
    for (path, usages) in &snapshot.raw_usages {
        if !snapshot.files.get(path).is_some_and(|file| file.valid) {
            continue;
        }
        for usage in usages {
            if !usage
                .segments
                .members
                .last()
                .is_some_and(|member| member == &range)
            {
                continue;
            }
            let Some(parent_address) = raw_parent_address(&usage.target) else {
                continue;
            };
            let Some(parent_row) = snapshot.row(&parent_address) else {
                continue;
            };
            if parent_row.category() != SymbolCategory::Document {
                continue;
            }
            let Some(text) = snapshot.text(path) else {
                continue;
            };
            let Some(typed) = text.get(range.clone()) else {
                continue;
            };
            let Ok(anchor) = SymbolId::parse(typed) else {
                continue;
            };
            let Some(candidates) = snapshot.heading_candidates.get(parent_row.file()) else {
                continue;
            };
            if !snapshot
                .files
                .get(parent_row.file())
                .is_some_and(|file| file.valid)
            {
                continue;
            }
            let Some(candidate) = candidates
                .iter()
                .find(|candidate| heading_matches(&candidate.forms, typed))
            else {
                continue;
            };
            let Some(revision) = snapshot
                .files
                .get(parent_row.file())
                .map(|file| file.revision.clone())
            else {
                continue;
            };
            repairs.push(Repair {
                action: RepairAction::AddressSection {
                    anchor: anchor.clone(),
                },
                edits: vec![FileTextEdits {
                    path: parent_row.file().to_owned(),
                    revision,
                    edits: vec![TextEdit::new(
                        candidate.position..candidate.position,
                        format!(" {{#{anchor}}}"),
                    )],
                }],
            });
        }
    }
    repairs
}

fn heading_matches(forms: &SearchForms, typed: &str) -> bool {
    let typed = normalize_search_text(typed);
    !typed.is_empty()
        && (forms.pinyin.starts_with(&typed)
            || forms.initials == typed
            || forms.normalized_name == typed
            || forms.id.starts_with(&typed))
}

fn raw_parent_address(target: &Target) -> Option<String> {
    let root = target.root()?;
    let members = target.members();
    let mut address = root.as_str().to_owned();
    for member in members.iter().take(members.len().saturating_sub(1)) {
        address.push('/');
        address.push_str(member.as_str());
    }
    Some(address)
}

fn similarity(left: &str, right: &str) -> u32 {
    let right = normalize_search_text(right);
    if right.is_empty() {
        return 0;
    }
    if *left == right {
        return 1000;
    }
    let mut prefix = 0u32;
    for (left_character, right_character) in left.chars().zip(right.chars()) {
        if left_character != right_character {
            break;
        }
        prefix += 1;
    }
    prefix.saturating_mul(10)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTextEdits {
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) edits: Vec<TextEdit>,
}

impl FileTextEdits {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn edits(&self) -> &[TextEdit] {
        &self.edits
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenamePlan {
    pub(crate) subject: RenameSubject,
    pub(crate) to: SymbolId,
    pub(crate) files: Vec<FileTextEdits>,
}

impl RenamePlan {
    pub fn subject(&self) -> &RenameSubject {
        &self.subject
    }

    pub fn to(&self) -> &SymbolId {
        &self.to
    }

    pub fn files(&self) -> &[FileTextEdits] {
        &self.files
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenameSubject {
    Reference(Target),
    Canvas(SymbolId),
}

pub fn plan_rename(
    snapshot: &SemanticSnapshot,
    from: &RenameSubject,
    to: &SymbolId,
) -> Result<RenamePlan, Diagnostic> {
    let subject = from.clone();
    parse_id(to.as_str())?;
    if to.is_base_variant() {
        return Err(Diagnostic::new(
            DiagnosticCode::INVALID_SCHEMA,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("id")
        .with_expected("a non-reserved id"));
    }
    let target = match from {
        RenameSubject::Reference(target) => target.clone(),
        RenameSubject::Canvas(_) => {
            return Ok(RenamePlan {
                subject,
                to: to.clone(),
                files: Vec::new(),
            });
        }
    };
    let root = target.root().ok_or_else(|| {
        Diagnostic::new(
            DiagnosticCode::new("project_model.ref.root_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
    })?;
    let member_index = target.members().len().checked_sub(1);
    if snapshot.duplicate_roots.contains_key(root) {
        return Err(root_ambiguity_diagnostic(snapshot, root));
    }
    let mut edits: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
    let definition_row = if let Some(index) = member_index {
        let mut address = root.as_str().to_owned();
        for member in &target.members()[..=index] {
            address.push('/');
            address.push_str(member.as_str());
        }
        snapshot.row(&address).cloned()
    } else {
        snapshot.row(root.as_str()).cloned()
    };
    let definition_row = definition_row.ok_or_else(|| {
        Diagnostic::new(
            DiagnosticCode::new("project_model.ref.root_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
    })?;
    let definition_valid = snapshot
        .files
        .get(definition_row.file())
        .is_some_and(|file| file.valid);
    if !definition_valid {
        return Err(Diagnostic::new(
            DiagnosticCode::UPSTREAM_SOURCE_INVALID,
            Severity::Error,
            definition_row.definition().clone(),
            definition_row.revision().to_owned(),
        )
        .with_field("definition")
        .with_expected("a valid source file"));
    }
    if let Some(index) = member_index {
        if target.members()[index].is_base_variant() {
            return Err(Diagnostic::new(
                DiagnosticCode::INVALID_SCHEMA,
                Severity::Error,
                definition_row.definition().clone(),
                definition_row.revision().to_owned(),
            )
            .with_field("id")
            .with_expected("a non-reserved variant id"));
        }
        let mut address = root.as_str().to_owned();
        for member in &target.members()[..index] {
            address.push('/');
            address.push_str(member.as_str());
        }
        let parent = snapshot.row(&address);
        let colliding = snapshot.symbols().any(|row| {
            row.address().starts_with(&format!("{address}/"))
                && row
                    .address()
                    .get(address.len()..)
                    .map_or(0, |rest| rest.matches('/').count())
                    == 1
                && row.members().last() == Some(to)
        });
        if parent.is_none() || colliding {
            return Err(Diagnostic::new(
                DiagnosticCode::DUPLICATE_ID,
                Severity::Error,
                definition_row.definition().clone(),
                definition_row.revision().to_owned(),
            )
            .with_field("id"));
        }
    } else if snapshot
        .root_rows
        .get(to)
        .is_some_and(|rows| !rows.is_empty())
        && to != root
    {
        return Err(Diagnostic::new(
            DiagnosticCode::DUPLICATE_ID,
            Severity::Error,
            definition_row.definition().clone(),
            definition_row.revision().to_owned(),
        )
        .with_field("id"));
    }
    let expected = if let Some(index) = member_index {
        target.members()[index].as_str()
    } else {
        root.as_str()
    };
    let Some(definition_text) = snapshot.text(definition_row.file()) else {
        return Err(Diagnostic::new(
            DiagnosticCode::STALE_PLAN,
            Severity::Error,
            definition_row.definition().clone(),
            definition_row.revision().to_owned(),
        )
        .with_field("id")
        .with_expected("the current definition text"));
    };
    if definition_text.get(definition_row.definition().clone()) != Some(expected) {
        return Err(Diagnostic::new(
            DiagnosticCode::STALE_PLAN,
            Severity::Error,
            definition_row.definition().clone(),
            definition_row.revision().to_owned(),
        )
        .with_field("id")
        .with_expected("the current definition text"));
    }
    edits
        .entry(definition_row.file().to_owned())
        .or_default()
        .push(TextEdit::new(
            definition_row.definition().clone(),
            to.as_str(),
        ));
    for (path, usages) in &snapshot.file_usages {
        let Some(text) = snapshot.text(path) else {
            continue;
        };
        if !snapshot.files.get(path).is_some_and(|file| file.valid) {
            continue;
        }
        for usage in usages {
            let Some(range) = reference_id_range(
                &usage.target,
                &usage.segments,
                root,
                target.members(),
                member_index,
            ) else {
                continue;
            };
            if text.get(range.clone()) != Some(expected) {
                continue;
            }
            edits
                .entry(path.clone())
                .or_default()
                .push(TextEdit::new(range.clone(), to.as_str()));
        }
    }
    let files = edits
        .into_iter()
        .map(|(path, mut edits)| {
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.range().start));
            (path, edits)
        })
        .filter_map(|(path, edits)| {
            snapshot.files.get(&path).map(|file| FileTextEdits {
                path,
                revision: file.revision.clone(),
                edits,
            })
        })
        .collect();
    Ok(RenamePlan {
        subject,
        to: to.clone(),
        files,
    })
}

fn reference_id_range<'a>(
    target: &Target,
    segments: &'a crate::compiler::UsageSegments,
    from_root: &SymbolId,
    from_members: &[SymbolId],
    member_index: Option<usize>,
) -> Option<&'a Range<usize>> {
    if target.root() != Some(from_root) {
        return None;
    }
    match member_index {
        Some(index) => {
            let prefix_end = index.checked_add(1)?;
            if target.members().get(..prefix_end) != from_members.get(..prefix_end) {
                return None;
            }
            segments.members.get(index)
        }
        None => Some(&segments.root),
    }
}

fn repaired_target(target: &Target, root: &SymbolId) -> Target {
    let mut repaired = Target::symbol(root.clone(), target.members().to_vec());
    if let Some(selector) = target.selector() {
        repaired = repaired.with_selector(selector);
    }
    repaired
}

fn relocated_failure(error: &Diagnostic, range: Range<usize>, revision: &str) -> Diagnostic {
    let mut relocated = Diagnostic::new(error.code(), error.severity(), range, revision);
    if let Some(field) = error.field() {
        relocated = relocated.with_field(field);
    }
    if let Some(expected) = error.expected() {
        relocated = relocated.with_expected(expected);
    }
    for related in error.related() {
        relocated = relocated.with_related(related.clone());
    }
    relocated
}

fn root_ambiguity_diagnostic(snapshot: &SemanticSnapshot, root: &SymbolId) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::new("project_model.ref.root_ambiguous"),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field("id");
    for row in snapshot.duplicate_root_rows(root) {
        diagnostic = diagnostic.with_related(crate::contracts::RelatedLocation::in_file(
            row.file().to_owned(),
            row.definition().clone(),
            row.revision().to_owned(),
        ));
    }
    diagnostic
}

pub fn plan_reference_repair(
    snapshot: &SemanticSnapshot,
    from: &SymbolId,
    to: &SymbolId,
) -> Result<Vec<FileTextEdits>, Diagnostic> {
    if from == to {
        return Err(Diagnostic::new(
            DiagnosticCode::INVALID_SCHEMA,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("id")
        .with_expected("a different id"));
    }
    if snapshot.duplicate_roots.contains_key(from) {
        return Err(root_ambiguity_diagnostic(snapshot, from));
    }
    if snapshot
        .root_rows
        .get(from)
        .is_some_and(|rows| !rows.is_empty())
    {
        return Err(Diagnostic::new(
            DiagnosticCode::DUPLICATE_ID,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("id")
        .with_expected("an absent old root"));
    }
    if snapshot.duplicate_roots.contains_key(to) {
        return Err(root_ambiguity_diagnostic(snapshot, to));
    }
    if !snapshot
        .root_rows
        .get(to)
        .is_some_and(|rows| rows.len() == 1)
    {
        return Err(Diagnostic::new(
            DiagnosticCode::new("project_model.ref.root_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("id"));
    }
    let mut edits: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
    for (path, usages) in &snapshot.raw_usages {
        let Some(file) = snapshot.files.get(path) else {
            continue;
        };
        if !file.valid {
            continue;
        }
        let Some(text) = snapshot.text(path) else {
            continue;
        };
        for usage in usages {
            let Some(range) = reference_id_range(&usage.target, &usage.segments, from, &[], None)
            else {
                continue;
            };
            if text.get(range.clone()) != Some(from.as_str()) {
                continue;
            }
            let repaired = repaired_target(&usage.target, to);
            if let Err(error) = resolve(snapshot, &repaired) {
                return Err(relocated_failure(&error, range.clone(), &file.revision));
            }
            edits
                .entry(path.clone())
                .or_default()
                .push(TextEdit::new(range.clone(), to.as_str()));
        }
    }
    Ok(edits
        .into_iter()
        .map(|(path, mut edits)| {
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.range().start));
            (path, edits)
        })
        .filter_map(|(path, edits)| {
            snapshot.files.get(&path).map(|file| FileTextEdits {
                path,
                revision: file.revision.clone(),
                edits,
            })
        })
        .collect())
}

pub fn find_references<'a>(snapshot: &'a SemanticSnapshot, target: &Target) -> Vec<&'a Usage> {
    snapshot.references(target).iter().collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::compiler::{parse_source, update_snapshot};
    use crate::contracts::{CreativeDefaults, SemanticSnapshot, SemanticUpdate, SourceFile};

    use super::{CompletionItem, CompletionQuery, complete};

    fn snapshot() -> SemanticSnapshot {
        let entity = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Rain Coat">
    <desc>Rain</desc>
    <media id="front" src="media/imports/front.png" name="Front Portrait" />
  </variant>
  <variant id="elder" name="Elder">
    <desc>Elder</desc>
  </variant>
</entity>
"#;
        let hall = r#"<entity id="elder-hall" kind="location" name="Elder Hall">
  <variant id="default" name="Night">
    <desc>Night</desc>
  </variant>
</entity>
"#;
        let update = SemanticUpdate::new()
            .with_defaults(CreativeDefaults::default())
            .with_file(parse_source(
                SourceFile::new(
                    "entities/hero.xml".to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(entity.as_bytes()),
                ),
                None,
            ))
            .with_file(parse_source(
                SourceFile::new(
                    "entities/elder-hall.xml".to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(hall.as_bytes()),
                ),
                None,
            ));
        update_snapshot(None, update)
    }

    #[test]
    fn empty_top_level_query_lists_only_root_symbols() {
        let snapshot = snapshot();
        let items = complete(&snapshot, CompletionQuery::new("@{", 2, 20));
        let addresses = items
            .iter()
            .map(CompletionItem::canonical_address)
            .collect::<Vec<_>>();
        assert_eq!(addresses, vec!["elder-hall", "hero"]);
        assert!(
            items
                .iter()
                .all(|item| !item.canonical_address().contains('/'))
        );
        let bare = complete(&snapshot, CompletionQuery::new("@", 1, 20));
        assert_eq!(bare.len(), 2);
        assert!(
            bare.iter()
                .all(|item| !item.canonical_address().contains('/'))
        );
    }

    #[test]
    fn top_level_search_reaches_variants_and_media_with_roots_first() {
        let snapshot = snapshot();
        let variant = complete(
            &snapshot,
            CompletionQuery::new("@{Rain", "@{Rain".len(), 20),
        );
        assert_eq!(
            variant
                .iter()
                .map(CompletionItem::canonical_address)
                .collect::<Vec<_>>(),
            vec!["hero/default"]
        );
        let media = complete(
            &snapshot,
            CompletionQuery::new("@{Front", "@{Front".len(), 20),
        );
        assert_eq!(
            media
                .iter()
                .map(CompletionItem::canonical_address)
                .collect::<Vec<_>>(),
            vec!["hero/default/front"]
        );
        let ranked = complete(
            &snapshot,
            CompletionQuery::new("@{Elder", "@{Elder".len(), 20),
        );
        let addresses = ranked
            .iter()
            .map(CompletionItem::canonical_address)
            .collect::<Vec<_>>();
        assert_eq!(addresses, vec!["elder-hall", "hero/elder"]);
        assert!(ranked[0].score() > ranked[1].score());
    }

    #[test]
    fn top_level_fuzzy_search_keeps_roots_ahead_of_descendants_without_duplicates() {
        let snapshot = snapshot();
        let items = complete(&snapshot, CompletionQuery::new("@{er", "@{er".len(), 20));
        let addresses = items
            .iter()
            .map(CompletionItem::canonical_address)
            .collect::<Vec<_>>();
        let first_nested = addresses
            .iter()
            .position(|address| address.contains('/'))
            .expect("the descendant variant matches");
        assert!(first_nested > 0);
        assert!(
            addresses[..first_nested]
                .iter()
                .all(|address| !address.contains('/'))
        );
        let mut unique = addresses.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), addresses.len());
    }

    #[test]
    fn bare_at_completion_respects_line_whitespace_and_identifier_boundaries() {
        let snapshot = snapshot();
        assert!(
            complete(
                &snapshot,
                CompletionQuery::new("user@hero", "user@hero".len(), 20)
            )
            .is_empty()
        );
        assert!(
            complete(
                &snapshot,
                CompletionQuery::new("foo_@hero", "foo_@hero".len(), 20)
            )
            .is_empty()
        );
        assert!(
            complete(
                &snapshot,
                CompletionQuery::new("@hero next", "@hero next".len(), 20)
            )
            .is_empty()
        );
        assert!(
            complete(
                &snapshot,
                CompletionQuery::new("@{hero} tail", "@{hero} tail".len(), 20)
            )
            .is_empty()
        );
        assert!(
            complete(
                &snapshot,
                CompletionQuery::new("@hero\nnext", "@hero\nnext".len(), 20)
            )
            .is_empty()
        );
        assert!(
            !complete(
                &snapshot,
                CompletionQuery::new("(@hero", "(@hero".len(), 20)
            )
            .is_empty()
        );
    }
}
