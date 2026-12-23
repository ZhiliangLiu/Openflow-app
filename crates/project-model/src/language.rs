use crate::compiler::{SelectorLabel, classify_path, file_scope, resolve, resolve_in_scope};
use crate::contracts::{
    Diagnostic, DiagnosticCode, MediaType, NodeKey, SemanticSnapshot, Severity, SourceLocation,
    SymbolCategory, SymbolId, SymbolRow, SymbolScope, Target, TextEdit, Usage, parse_id,
    selector_text,
};
use crate::schema::normalize_search_text;
use crate::syntax::SelectorValue;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use pinyin::ToPinyinMulti;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

const PINYIN_FORM_LIMIT: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PinyinForm {
    pub(crate) full: String,
    pub(crate) initials: String,
    pub(crate) full_boundaries: Vec<usize>,
    pub(crate) initial_boundaries: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchForms {
    pub(crate) normalized_name: String,
    pub(crate) normalized_aliases: Vec<String>,
    pub(crate) pinyin_forms: Vec<PinyinForm>,
    pub(crate) normalized_detail: String,
    pub(crate) id: String,
    pub(crate) name_char_len: usize,
    pub(crate) ascii_present: u128,
}

impl SearchForms {
    pub fn new(name: &str, aliases: &[String], id: &SymbolId) -> Self {
        Self::for_candidate(name, aliases, id.as_str(), None)
    }

    pub fn for_candidate(name: &str, aliases: &[String], id: &str, detail: Option<&str>) -> Self {
        let normalized_name = normalize_search_text(name);
        let normalized_aliases = aliases
            .iter()
            .map(|alias| normalize_search_text(alias))
            .collect::<Vec<_>>();
        let pinyin_forms = pinyin_forms(name);
        let normalized_detail = detail.map(normalize_search_text).unwrap_or_default();
        let name_char_len = name.chars().count();
        let mut ascii_present = ascii_presence(&normalized_name);
        for alias in &normalized_aliases {
            ascii_present |= ascii_presence(alias);
        }
        for form in &pinyin_forms {
            ascii_present |= ascii_presence(&form.full);
            ascii_present |= ascii_presence(&form.initials);
        }
        ascii_present |= ascii_presence(&normalized_detail);
        ascii_present |= ascii_presence(id);
        Self {
            normalized_name,
            normalized_aliases,
            pinyin_forms,
            normalized_detail,
            id: id.to_owned(),
            name_char_len,
            ascii_present,
        }
    }

    pub(crate) fn from_symbol(
        name: &str,
        aliases: &[String],
        id: &SymbolId,
        summary: Option<&str>,
        description: Option<&str>,
    ) -> Self {
        let mut detail = String::new();
        if let Some(summary) = summary.filter(|text| !text.is_empty()) {
            detail.push_str(summary);
            detail.push('\n');
        }
        if let Some(description) = description.filter(|text| !text.is_empty()) {
            detail.push_str(description);
        }
        Self::for_candidate(
            name,
            aliases,
            id.as_str(),
            (!detail.is_empty()).then_some(detail.as_str()),
        )
    }

    pub(crate) fn from_parts(name: &str, aliases: &[String], id: &str) -> Self {
        Self::for_candidate(name, aliases, id, None)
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
        self.pinyin_forms
            .first()
            .map_or("", |form| form.full.as_str())
    }

    pub fn initials(&self) -> &str {
        self.pinyin_forms
            .first()
            .map_or("", |form| form.initials.as_str())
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

fn pinyin_forms(name: &str) -> Vec<PinyinForm> {
    let mut forms = vec![PinyinForm::default()];
    for character in name.nfc() {
        let mut options = Vec::<(String, char)>::new();
        if let Some(readings) = character.to_pinyin_multi() {
            for reading in readings {
                let plain = reading.plain();
                if !options.iter().any(|(existing, _)| existing == plain)
                    && let Some(initial) = plain.chars().next()
                {
                    options.push((plain.to_owned(), initial));
                }
            }
        } else if character.is_ascii_alphanumeric() {
            let lower = character.to_ascii_lowercase();
            options.push((lower.to_string(), lower));
        }
        if options.is_empty() {
            continue;
        }
        let mut next = Vec::new();
        let mut full = true;
        for form in &forms {
            for (plain, initial) in &options {
                if next.len() >= PINYIN_FORM_LIMIT {
                    full = false;
                    break;
                }
                let mut expanded = form.clone();
                let full_boundary = expanded.full.len();
                let initial_boundary = expanded.initials.len();
                if !character.is_ascii() {
                    expanded.full_boundaries.push(full_boundary);
                    expanded.initial_boundaries.push(initial_boundary);
                }
                expanded.full.push_str(plain);
                expanded.initials.push(*initial);
                next.push(expanded);
            }
            if !full {
                break;
            }
        }
        if !next.is_empty() {
            forms = next;
        }
    }
    forms
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionQuery<'source> {
    pub(crate) source: &'source str,
    pub(crate) cursor_byte: usize,
    pub(crate) limit: usize,
    pub(crate) recency: Option<Vec<String>>,
    pub(crate) scope: Option<SymbolScope>,
}

impl<'source> CompletionQuery<'source> {
    pub fn new(source: &'source str, cursor_byte: usize, limit: usize) -> Self {
        Self {
            source,
            cursor_byte,
            limit,
            recency: None,
            scope: None,
        }
    }

    pub fn with_recency(mut self, recency: &[String]) -> Self {
        self.recency = Some(recency.to_vec());
        self
    }

    pub fn with_scope(mut self, scope: &SymbolScope) -> Self {
        self.scope = Some(scope.clone());
        self
    }

    pub fn scope(&self) -> Option<&SymbolScope> {
        self.scope.as_ref()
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
    pub(crate) match_ranges: Vec<Range<usize>>,
    pub(crate) pinyin_only: bool,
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

    pub fn match_ranges(&self) -> &[Range<usize>] {
        &self.match_ranges
    }

    pub fn pinyin_only(&self) -> bool {
        self.pinyin_only
    }

    pub fn preview(&self) -> &str {
        &self.preview
    }

    pub fn score(&self) -> u32 {
        self.score
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MatchTier {
    Exact = 1,
    NamePrefix = 2,
    PinyinPrefix = 3,
    NameSubstring = 4,
    PinyinBoundary = 5,
    Fuzzy = 6,
    Description = 7,
}

impl MatchTier {
    fn base_score(self) -> u32 {
        (8 - self as u32) * 100_000_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MatchCore {
    tier: MatchTier,
    converted_pinyin: bool,
    position: usize,
    name_len: usize,
    matched: CompletionMatch,
    pinyin_only: bool,
    fuzzy_name: bool,
}

impl MatchCore {
    fn rank(&self) -> (u8, MatchTier) {
        let group = match self.tier {
            MatchTier::Description => 2,
            _ if self.converted_pinyin => 1,
            _ => 0,
        };
        (group, self.tier)
    }

    fn score(&self) -> u32 {
        let direct_offset = if !self.converted_pinyin && self.tier != MatchTier::Description {
            1_000_000_000
        } else {
            0
        };
        let position_bonus = 1_000_000u32.saturating_sub((self.position.min(1000) as u32) * 1000);
        let length_bonus = 500_000u32.saturating_sub((self.name_len.min(1000) as u32) * 500);
        self.tier
            .base_score()
            .saturating_add(direct_offset)
            .saturating_add(position_bonus)
            .saturating_add(length_bonus)
    }

    fn score_for(&self, nested: bool) -> u32 {
        let score = self.score();
        if nested {
            score.saturating_sub(30_000_000)
        } else {
            score
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchQuery {
    pub(crate) normalized: String,
    pub(crate) converted_pinyin: Vec<String>,
    pub(crate) ascii_mask: u128,
}

impl SearchQuery {
    pub fn new(query: &str) -> Self {
        let normalized = normalize_search_text(query);
        let needs_conversion = normalized
            .chars()
            .any(|character| character.to_pinyin_multi().is_some());
        let converted_pinyin = if needs_conversion {
            let mut converted = Vec::new();
            for form in pinyin_forms(&normalized) {
                if !form.full.is_empty() && !converted.contains(&form.full) {
                    converted.push(form.full);
                }
            }
            converted
        } else {
            Vec::new()
        };
        let ascii_mask = ascii_presence(&normalized);
        Self {
            normalized,
            converted_pinyin,
            ascii_mask,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.normalized.is_empty()
    }

    pub fn normalized(&self) -> &str {
        &self.normalized
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchMatch {
    pub(crate) score: u32,
    pub(crate) label_ranges: Vec<Range<usize>>,
    pub(crate) pinyin_only: bool,
    pub(crate) matched: CompletionMatch,
}

impl SearchMatch {
    pub fn score(&self) -> u32 {
        self.score
    }

    pub fn label_ranges(&self) -> &[Range<usize>] {
        &self.label_ranges
    }

    pub fn pinyin_only(&self) -> bool {
        self.pinyin_only
    }

    pub fn matched(&self) -> CompletionMatch {
        self.matched
    }
}

#[derive(Debug)]
pub struct SearchMatcher {
    matcher: Matcher,
    haystack_buffer: Vec<char>,
    needle_buffer: Vec<char>,
    indices_buffer: Vec<u32>,
}

impl Default for SearchMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchMatcher {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            haystack_buffer: Vec::new(),
            needle_buffer: Vec::new(),
            indices_buffer: Vec::new(),
        }
    }

    pub fn match_forms(&mut self, forms: &SearchForms, query: &SearchQuery) -> Option<SearchMatch> {
        let core = self.score_core(forms, query)?;
        let label_ranges = self.label_ranges_for(forms, query, &core);
        Some(SearchMatch {
            score: core.score(),
            label_ranges,
            pinyin_only: core.pinyin_only,
            matched: core.matched,
        })
    }

    fn score_core(&mut self, forms: &SearchForms, query: &SearchQuery) -> Option<MatchCore> {
        if query.is_empty() {
            return None;
        }
        if query.converted_pinyin.is_empty() && !forms.covers_ascii(query.ascii_mask) {
            return None;
        }
        let needle = query.normalized.as_str();
        if let Some(core) = match_exact(forms, needle) {
            return Some(core);
        }
        if let Some(core) = match_name_prefix(forms, needle) {
            return Some(core);
        }
        if query.converted_pinyin.is_empty() {
            if let Some(core) = match_pinyin_prefix(forms, query) {
                return Some(core);
            }
            if let Some(core) = match_name_substring(forms, needle) {
                return Some(core);
            }
            if let Some(core) = match_pinyin_boundary(forms, query) {
                return Some(core);
            }
            if let Some(core) = match_alias_substring(forms, needle) {
                return Some(core);
            }
            if let Some(core) = self.match_fuzzy_direct(forms, needle) {
                return Some(core);
            }
            return match_detail(forms, needle);
        }
        if let Some(core) = match_name_substring(forms, needle) {
            return Some(core);
        }
        if let Some(core) = match_alias_substring(forms, needle) {
            return Some(core);
        }
        if let Some(core) = self.match_fuzzy_direct(forms, needle) {
            return Some(core);
        }
        if let Some(core) = match_pinyin_prefix(forms, query) {
            return Some(core);
        }
        if let Some(core) = match_pinyin_boundary(forms, query) {
            return Some(core);
        }
        if let Some(core) = self.match_fuzzy_converted(forms, query) {
            return Some(core);
        }
        match_detail(forms, needle)
    }

    fn match_fuzzy_direct(&mut self, forms: &SearchForms, needle: &str) -> Option<MatchCore> {
        let mut matched = CompletionMatch::default();
        let mut name_indices_position = None;
        if let Some(position) = fuzzy_name_position(
            &mut self.matcher,
            &mut self.haystack_buffer,
            &mut self.needle_buffer,
            &mut self.indices_buffer,
            &forms.normalized_name,
            needle,
        ) {
            matched.name = true;
            name_indices_position = Some(position);
        }
        for alias in &forms.normalized_aliases {
            if fuzzy_exists(
                &mut self.matcher,
                &mut self.haystack_buffer,
                &mut self.needle_buffer,
                alias,
                needle,
            ) {
                matched.alias = true;
            }
        }
        if needle.is_ascii() {
            for form in &forms.pinyin_forms {
                if fuzzy_exists(
                    &mut self.matcher,
                    &mut self.haystack_buffer,
                    &mut self.needle_buffer,
                    &form.full,
                    needle,
                ) {
                    matched.pinyin = true;
                }
                if fuzzy_exists(
                    &mut self.matcher,
                    &mut self.haystack_buffer,
                    &mut self.needle_buffer,
                    &form.initials,
                    needle,
                ) {
                    matched.initials = true;
                }
            }
        }
        if fuzzy_exists(
            &mut self.matcher,
            &mut self.haystack_buffer,
            &mut self.needle_buffer,
            &forms.id,
            needle,
        ) {
            matched.id = true;
        }
        let direct_match =
            matched.name || matched.alias || matched.pinyin || matched.initials || matched.id;
        if direct_match {
            let pinyin_only = !matched.name && !matched.alias && !matched.id;
            return Some(MatchCore {
                tier: MatchTier::Fuzzy,
                converted_pinyin: false,
                position: name_indices_position.unwrap_or(0),
                name_len: forms.name_char_len,
                matched,
                pinyin_only,
                fuzzy_name: matched.name,
            });
        }
        None
    }

    fn match_fuzzy_converted(
        &mut self,
        forms: &SearchForms,
        query: &SearchQuery,
    ) -> Option<MatchCore> {
        let mut converted_match = false;
        for converted in &query.converted_pinyin {
            for form in &forms.pinyin_forms {
                if fuzzy_exists(
                    &mut self.matcher,
                    &mut self.haystack_buffer,
                    &mut self.needle_buffer,
                    &form.full,
                    converted,
                ) {
                    converted_match = true;
                    break;
                }
            }
            if converted_match {
                break;
            }
        }
        converted_match.then(|| {
            let mut matched = CompletionMatch::default();
            matched.pinyin = true;
            MatchCore {
                tier: MatchTier::Fuzzy,
                converted_pinyin: true,
                position: 0,
                name_len: forms.name_char_len,
                matched,
                pinyin_only: true,
                fuzzy_name: false,
            }
        })
    }

    fn label_ranges_for(
        &mut self,
        forms: &SearchForms,
        query: &SearchQuery,
        core: &MatchCore,
    ) -> Vec<Range<usize>> {
        if core.fuzzy_name {
            self.indices_buffer.clear();
            if fuzzy_indices(
                &mut self.matcher,
                &mut self.haystack_buffer,
                &mut self.needle_buffer,
                &mut self.indices_buffer,
                &forms.normalized_name,
                &query.normalized,
            )
            .is_none()
            {
                return Vec::new();
            }
            return indices_to_ranges(&mut self.indices_buffer, forms.name_char_len);
        }
        let needle_chars = query.normalized.chars().count();
        if core.matched.name {
            let range = match core.tier {
                MatchTier::Exact => 0..forms.name_char_len,
                MatchTier::NamePrefix => 0..needle_chars.min(forms.name_char_len),
                MatchTier::NameSubstring => {
                    let position = char_position_of(&forms.normalized_name, &query.normalized)
                        .unwrap_or(core.position);
                    position..(position + needle_chars).min(forms.name_char_len)
                }
                MatchTier::PinyinPrefix
                | MatchTier::PinyinBoundary
                | MatchTier::Fuzzy
                | MatchTier::Description => return Vec::new(),
            };
            return if range.start < range.end {
                vec![range]
            } else {
                Vec::new()
            };
        }
        if core.matched.alias
            && let Some(range) = char_range_of(&forms.normalized_name, &query.normalized)
            && range.start < range.end.min(forms.name_char_len)
        {
            return vec![range.start..range.end.min(forms.name_char_len)];
        }
        Vec::new()
    }
}

fn match_exact(forms: &SearchForms, needle: &str) -> Option<MatchCore> {
    let mut matched = CompletionMatch::default();
    if forms.normalized_name == needle {
        matched.name = true;
    }
    if forms.normalized_aliases.iter().any(|alias| alias == needle) {
        matched.alias = true;
    }
    if forms.id == needle {
        matched.id = true;
    }
    if !matched.name && !matched.alias && !matched.id {
        return None;
    }
    Some(MatchCore {
        tier: MatchTier::Exact,
        converted_pinyin: false,
        position: 0,
        name_len: forms.name_char_len,
        matched,
        pinyin_only: false,
        fuzzy_name: false,
    })
}

fn match_name_prefix(forms: &SearchForms, needle: &str) -> Option<MatchCore> {
    let mut matched = CompletionMatch::default();
    if forms.normalized_name.starts_with(needle) {
        matched.name = true;
    }
    if forms
        .normalized_aliases
        .iter()
        .any(|alias| alias.starts_with(needle))
    {
        matched.alias = true;
    }
    if !matched.name && !matched.alias {
        return None;
    }
    Some(MatchCore {
        tier: MatchTier::NamePrefix,
        converted_pinyin: false,
        position: 0,
        name_len: forms.name_char_len,
        matched,
        pinyin_only: false,
        fuzzy_name: false,
    })
}

fn match_pinyin_prefix(forms: &SearchForms, query: &SearchQuery) -> Option<MatchCore> {
    let needle = query.normalized.as_str();
    let mut matched = CompletionMatch::default();
    for form in &forms.pinyin_forms {
        if form.full.starts_with(needle) {
            matched.pinyin = true;
        }
        if form.initials.starts_with(needle) {
            matched.initials = true;
        }
    }
    if matched.pinyin || matched.initials {
        return Some(MatchCore {
            tier: MatchTier::PinyinPrefix,
            converted_pinyin: false,
            position: 0,
            name_len: forms.name_char_len,
            matched,
            pinyin_only: true,
            fuzzy_name: false,
        });
    }
    for converted in &query.converted_pinyin {
        for form in &forms.pinyin_forms {
            if form.full.starts_with(converted.as_str()) {
                let mut matched = CompletionMatch::default();
                matched.pinyin = true;
                return Some(MatchCore {
                    tier: MatchTier::PinyinPrefix,
                    converted_pinyin: true,
                    position: 0,
                    name_len: forms.name_char_len,
                    matched,
                    pinyin_only: true,
                    fuzzy_name: false,
                });
            }
        }
    }
    None
}

fn match_name_substring(forms: &SearchForms, needle: &str) -> Option<MatchCore> {
    let position = char_position_of(&forms.normalized_name, needle)?;
    let mut matched = CompletionMatch::default();
    matched.name = true;
    Some(MatchCore {
        tier: MatchTier::NameSubstring,
        converted_pinyin: false,
        position,
        name_len: forms.name_char_len,
        matched,
        pinyin_only: false,
        fuzzy_name: false,
    })
}

fn match_alias_substring(forms: &SearchForms, needle: &str) -> Option<MatchCore> {
    let position = forms
        .normalized_aliases
        .iter()
        .filter_map(|alias| char_position_of(alias, needle))
        .min()?;
    let mut matched = CompletionMatch::default();
    matched.alias = true;
    Some(MatchCore {
        tier: MatchTier::NameSubstring,
        converted_pinyin: false,
        position,
        name_len: forms.name_char_len,
        matched,
        pinyin_only: false,
        fuzzy_name: false,
    })
}

fn match_pinyin_boundary(forms: &SearchForms, query: &SearchQuery) -> Option<MatchCore> {
    let needle = query.normalized.as_str();
    let mut matched = CompletionMatch::default();
    let mut best_position: Option<usize> = None;
    for form in &forms.pinyin_forms {
        if let Some(position) = pinyin_boundary_position(&form.full, &form.full_boundaries, needle)
        {
            matched.pinyin = true;
            best_position = Some(best_position.map_or(position, |best| best.min(position)));
        }
        if let Some(position) =
            pinyin_boundary_position(&form.initials, &form.initial_boundaries, needle)
        {
            matched.initials = true;
            best_position = Some(best_position.map_or(position, |best| best.min(position)));
        }
    }
    if matched.pinyin || matched.initials {
        return Some(MatchCore {
            tier: MatchTier::PinyinBoundary,
            converted_pinyin: false,
            position: best_position.unwrap_or(0),
            name_len: forms.name_char_len,
            matched,
            pinyin_only: true,
            fuzzy_name: false,
        });
    }
    for converted in &query.converted_pinyin {
        for form in &forms.pinyin_forms {
            if let Some(position) =
                pinyin_boundary_position(&form.full, &form.full_boundaries, converted)
            {
                let mut matched = CompletionMatch::default();
                matched.pinyin = true;
                return Some(MatchCore {
                    tier: MatchTier::PinyinBoundary,
                    converted_pinyin: true,
                    position,
                    name_len: forms.name_char_len,
                    matched,
                    pinyin_only: true,
                    fuzzy_name: false,
                });
            }
        }
    }
    None
}

fn match_detail(forms: &SearchForms, needle: &str) -> Option<MatchCore> {
    let position = char_position_of(&forms.normalized_detail, needle)?;
    Some(MatchCore {
        tier: MatchTier::Description,
        converted_pinyin: false,
        position,
        name_len: forms.name_char_len,
        matched: CompletionMatch::default(),
        pinyin_only: false,
        fuzzy_name: false,
    })
}

fn pinyin_boundary_position(text: &str, boundaries: &[usize], needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    boundaries.iter().find_map(|start| {
        let rest = text.get(*start..)?;
        rest.starts_with(needle)
            .then(|| text.get(..*start).map(|prefix| prefix.chars().count()))
            .flatten()
    })
}

fn char_position_of(text: &str, needle: &str) -> Option<usize> {
    let byte = text.find(needle)?;
    Some(text.get(..byte)?.chars().count())
}

fn char_range_of(text: &str, needle: &str) -> Option<Range<usize>> {
    let start = char_position_of(text, needle)?;
    Some(start..start + needle.chars().count())
}

fn fuzzy_name_position(
    matcher: &mut Matcher,
    haystack_buffer: &mut Vec<char>,
    needle_buffer: &mut Vec<char>,
    indices_buffer: &mut Vec<u32>,
    haystack: &str,
    needle: &str,
) -> Option<usize> {
    indices_buffer.clear();
    if fuzzy_indices(
        matcher,
        haystack_buffer,
        needle_buffer,
        indices_buffer,
        haystack,
        needle,
    )
    .is_none()
    {
        return None;
    }
    Some(
        indices_buffer
            .iter()
            .map(|index| *index as usize)
            .min()
            .unwrap_or(0),
    )
}

fn fuzzy_indices(
    matcher: &mut Matcher,
    haystack_buffer: &mut Vec<char>,
    needle_buffer: &mut Vec<char>,
    indices_buffer: &mut Vec<u32>,
    haystack: &str,
    needle: &str,
) -> Option<u16> {
    if haystack.is_empty() || needle.is_empty() {
        return None;
    }
    let haystack = Utf32Str::new(haystack, haystack_buffer);
    let needle = Utf32Str::new(needle, needle_buffer);
    matcher.fuzzy_indices(haystack, needle, indices_buffer)
}

fn fuzzy_exists(
    matcher: &mut Matcher,
    haystack_buffer: &mut Vec<char>,
    needle_buffer: &mut Vec<char>,
    haystack: &str,
    needle: &str,
) -> bool {
    if haystack.is_empty() || needle.is_empty() {
        return false;
    }
    let haystack = Utf32Str::new(haystack, haystack_buffer);
    let needle = Utf32Str::new(needle, needle_buffer);
    matcher.fuzzy_match(haystack, needle).is_some()
}

fn indices_to_ranges(indices: &mut Vec<u32>, name_len: usize) -> Vec<Range<usize>> {
    indices.sort_unstable();
    indices.dedup();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for index in indices.iter().map(|index| *index as usize) {
        if index >= name_len {
            continue;
        }
        if let Some(last) = ranges.last_mut()
            && last.end == index
        {
            last.end = index + 1;
        } else {
            ranges.push(index..index + 1);
        }
    }
    ranges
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
    let scope = query.scope.clone().unwrap_or(SymbolScope::Global);
    complete_in_scope(snapshot, &scope, query)
}

pub fn complete_in_scope(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    query: CompletionQuery<'_>,
) -> Vec<CompletionItem> {
    let Some(context) = ReferenceContext::at(query.source, query.cursor_byte) else {
        return Vec::new();
    };
    if context.body.contains('#') {
        return complete_selector(snapshot, scope, &context, query.limit);
    }
    complete_path(
        snapshot,
        scope,
        &context,
        query.limit,
        query.recency.as_deref().unwrap_or(&[]),
    )
}

fn site_allows_row(site_scope: &SymbolScope, row: &SymbolRow) -> bool {
    row.scope() == &SymbolScope::Global || row.scope() == site_scope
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
    scope: &SymbolScope,
    context: &ReferenceContext,
    limit: usize,
) -> Vec<CompletionItem> {
    let Some((address, selector_prefix)) = context.body.split_once('#') else {
        return Vec::new();
    };
    let Ok(target) = Target::parse(address) else {
        return Vec::new();
    };
    let Ok(resolved) = resolve_in_scope(snapshot, scope, &target) else {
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
            SelectorValue::Anchor,
            SelectorValue::Image,
        ]),
        SymbolCategory::Variant => selectors.extend([
            SelectorValue::Name,
            SelectorValue::Desc,
            SelectorValue::Anchor,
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
                match_ranges: Vec::new(),
                pinyin_only: false,
                preview: String::new(),
                score: u32::MAX - index as u32,
            },
        )
        .collect()
}

fn complete_path(
    snapshot: &SemanticSnapshot,
    site_scope: &SymbolScope,
    context: &ReferenceContext,
    limit: usize,
    recent: &[String],
) -> Vec<CompletionItem> {
    let body = context.body.as_str();
    let (parent, prefix) = match body.rsplit_once('/') {
        Some((parent, prefix)) => (parent, prefix),
        None => ("", body),
    };
    let mut resolved_parent_scope = SymbolScope::Global;
    let parent_address = if parent.is_empty() {
        None
    } else {
        let Ok(target) = Target::parse(parent) else {
            return Vec::new();
        };
        match resolve_in_scope(snapshot, site_scope, &target) {
            Ok(resolved) => {
                resolved_parent_scope = resolved.scope().clone();
                Some(resolved.address().to_owned())
            }
            Err(_) => return Vec::new(),
        }
    };
    let normalized_prefix = normalize_search_text(prefix);
    let top_level = parent_address.is_none();
    let candidates = match &parent_address {
        Some(parent_address) => snapshot
            .children_of_in(&resolved_parent_scope, parent_address)
            .unwrap_or_default()
            .iter()
            .filter_map(|address| snapshot.row_in_scope(&resolved_parent_scope, address))
            .collect::<Vec<_>>(),
        None if normalized_prefix.is_empty() => snapshot
            .root_symbols()
            .filter(|row| site_allows_row(site_scope, row))
            .collect::<Vec<_>>(),
        None => {
            let mut candidates = snapshot
                .root_symbols()
                .filter(|row| site_allows_row(site_scope, row))
                .collect::<Vec<_>>();
            let has_project_root = candidates
                .iter()
                .any(|row| row.category() == SymbolCategory::Project);
            candidates.extend(snapshot.symbols().filter(|row| {
                site_allows_row(site_scope, row)
                    && row.address().contains('/')
                    && !(has_project_root && row.category() == SymbolCategory::Project)
            }));
            candidates
        }
    };
    if normalized_prefix.is_empty() {
        let mut candidates = candidates;
        let compare = |left: &&crate::contracts::SymbolRow,
                       right: &&crate::contracts::SymbolRow| {
            recency_rank(recent, left.address())
                .cmp(&recency_rank(recent, right.address()))
                .then_with(|| compare_display_order(left, right))
        };
        if candidates.len() > limit {
            candidates.select_nth_unstable_by(limit, compare);
            candidates.truncate(limit);
        }
        candidates.sort_by(compare);
        return candidates
            .into_iter()
            .map(|row| {
                completion_item(
                    row,
                    context,
                    0,
                    CompletionMatch::default(),
                    Vec::new(),
                    false,
                )
            })
            .collect();
    }
    let search_query = SearchQuery::new(&normalized_prefix);
    let mut matcher = SearchMatcher::new();
    let mut scored: Vec<(MatchCore, &crate::contracts::SymbolRow, usize)> = Vec::new();
    for row in candidates {
        let Some(core) = matcher.score_core(row.search(), &search_query) else {
            continue;
        };
        let recent_rank = recency_rank(recent, row.address());
        scored.push((core, row, recent_rank));
    }
    let compare = |left: &(MatchCore, &crate::contracts::SymbolRow, usize),
                   right: &(MatchCore, &crate::contracts::SymbolRow, usize)| {
        let left_nested = top_level && left.1.address().contains('/');
        let right_nested = top_level && right.1.address().contains('/');
        left.0
            .rank()
            .cmp(&right.0.rank())
            .then_with(|| left_nested.cmp(&right_nested))
            .then_with(|| left.2.cmp(&right.2))
            .then_with(|| left.0.position.cmp(&right.0.position))
            .then_with(|| left.0.name_len.cmp(&right.0.name_len))
            .then_with(|| compare_display_order(left.1, right.1))
    };
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, compare);
        scored.truncate(limit);
    }
    scored.sort_by(compare);
    scored
        .into_iter()
        .map(|(core, row, _)| {
            let nested = top_level && row.address().contains('/');
            let ranges = matcher.label_ranges_for(row.search(), &search_query, &core);
            completion_item(
                row,
                context,
                core.score_for(nested),
                core.matched,
                ranges,
                core.pinyin_only,
            )
        })
        .collect()
}

fn recency_rank(recent: &[String], address: &str) -> usize {
    recent
        .iter()
        .position(|item| item == address)
        .unwrap_or(usize::MAX)
}

fn compare_display_order(
    left: &crate::contracts::SymbolRow,
    right: &crate::contracts::SymbolRow,
) -> Ordering {
    left.search()
        .pinyin()
        .cmp(right.search().pinyin())
        .then_with(|| {
            left.search()
                .normalized_name()
                .cmp(right.search().normalized_name())
        })
        .then_with(|| left.display_name().cmp(right.display_name()))
        .then_with(|| left.address().cmp(right.address()))
}

fn completion_item(
    row: &crate::contracts::SymbolRow,
    context: &ReferenceContext,
    score: u32,
    matched: CompletionMatch,
    match_ranges: Vec<Range<usize>>,
    pinyin_only: bool,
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
        match_ranges,
        pinyin_only,
        preview,
        score,
    }
}

pub fn hover(snapshot: &SemanticSnapshot, target: &Target) -> Result<HoverData, Diagnostic> {
    let resolved = resolve(snapshot, target)?;
    Ok(HoverData {
        display_path: resolved.display_path().to_owned(),
        address: resolved.target().as_str().to_owned(),
        category: resolved.category(),
        selector: resolved.selector_label(),
        summary: resolved.summary().map(str::to_owned),
        description: resolved.description().map(str::to_owned),
        media_path: resolved.media().map(|media| media.path().to_owned()),
        media_type: resolved.media().map(|media| media.media_type()),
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

fn file_matches_diagnostic(
    snapshot: &SemanticSnapshot,
    path: &str,
    diagnostic: &Diagnostic,
) -> bool {
    let Some(file) = snapshot.files.get(path) else {
        return false;
    };
    if !file.valid {
        return false;
    }
    if !diagnostic.revision().is_empty() && file.revision != diagnostic.revision() {
        return false;
    }
    snapshot
        .reference_diagnostics
        .get(path)
        .is_some_and(|diagnostics| {
            diagnostics.iter().any(|entry| {
                entry.code() == diagnostic.code()
                    && entry.range() == diagnostic.range()
                    && (diagnostic.revision().is_empty()
                        || entry.revision() == diagnostic.revision())
            })
        })
}

fn resolved_parent_row<'a>(
    snapshot: &'a SemanticSnapshot,
    site_scope: &SymbolScope,
    parent_address: &str,
) -> Option<&'a SymbolRow> {
    snapshot
        .row_in_scope(site_scope, parent_address)
        .or_else(|| snapshot.row_in_scope(&SymbolScope::Global, parent_address))
}

fn member_retarget_repairs(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair> {
    if diagnostic.code() != DiagnosticCode::new("project_model.ref.member_missing") {
        return Vec::new();
    }
    let range = diagnostic.range().clone();
    let mut repairs = Vec::new();
    for (path, usages) in snapshot.raw_usages.iter() {
        if !file_matches_diagnostic(snapshot, path, diagnostic) {
            continue;
        }
        let site_scope = file_scope(snapshot, path);
        for usage in usages {
            let offender = usage
                .segments
                .members
                .iter()
                .any(|member_range| member_range == &range);
            if !offender {
                continue;
            }
            if resolve_in_scope(snapshot, &site_scope, &usage.target).is_ok() {
                continue;
            }
            let Some(parent_address) = raw_parent_address(&usage.target) else {
                continue;
            };
            let Some(parent_row) = resolved_parent_row(snapshot, &site_scope, &parent_address)
            else {
                continue;
            };
            let parent_scope = parent_row.scope().clone();
            let Some(text) = snapshot.text(path) else {
                continue;
            };
            let Some(typed) = text.get(range.clone()) else {
                continue;
            };
            let mut best: Option<(u32, SymbolId)> = None;
            for child in snapshot.rows_in_scope(&parent_scope) {
                if !site_allows_row(&site_scope, child) {
                    continue;
                }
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
        if !file_matches_diagnostic(snapshot, path, diagnostic) {
            continue;
        }
        let site_scope = file_scope(snapshot, path);
        for usage in usages {
            if !usage
                .segments
                .members
                .last()
                .is_some_and(|member| member == &range)
            {
                continue;
            }
            if resolve_in_scope(snapshot, &site_scope, &usage.target).is_ok() {
                continue;
            }
            let Some(parent_address) = raw_parent_address(&usage.target) else {
                continue;
            };
            let Some(parent_row) = resolved_parent_row(snapshot, &site_scope, &parent_address)
            else {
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
        && (forms
            .pinyin_forms
            .iter()
            .any(|form| form.full.starts_with(&typed) || form.initials == typed)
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
    ScopedReference {
        scope: SymbolScope,
        target: Target,
    },
}

pub fn plan_rename(
    snapshot: &SemanticSnapshot,
    from: &RenameSubject,
    to: &SymbolId,
) -> Result<RenamePlan, Diagnostic> {
    match from {
        RenameSubject::ScopedReference { scope, .. } => plan_rename_in(snapshot, scope, from, to),
        RenameSubject::Reference(_) | RenameSubject::Canvas(_) => {
            plan_rename_in(snapshot, &SymbolScope::Global, from, to)
        }
    }
}

pub fn plan_rename_in(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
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
    let (target, target_scope) = match from {
        RenameSubject::Reference(target) => (target.clone(), scope.clone()),
        RenameSubject::Canvas(_) => {
            return Ok(RenamePlan {
                subject,
                to: to.clone(),
                files: Vec::new(),
            });
        }
        RenameSubject::ScopedReference {
            scope: embedded,
            target,
        } => (target.clone(), embedded.clone()),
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
    let root_key = NodeKey::new(target_scope.clone(), root.clone());
    if snapshot.duplicate_roots.contains_key(&root_key) {
        return Err(root_ambiguity_diagnostic(snapshot, &root_key));
    }
    let mut edits: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
    let definition_row = if let Some(index) = member_index {
        let mut address = root.as_str().to_owned();
        for member in &target.members()[..=index] {
            address.push('/');
            address.push_str(member.as_str());
        }
        snapshot.row_in_scope(&target_scope, &address).cloned()
    } else {
        snapshot.row_in_scope(&target_scope, root.as_str()).cloned()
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
        let parent = snapshot.row_in_scope(&target_scope, &address);
        let colliding = to != &target.members()[index]
            && snapshot.rows_in_scope(&target_scope).any(|row| {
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
    } else if to != root {
        let collision = if target_scope.is_global() {
            snapshot.root_rows.keys().any(|key| key.id() == to)
        } else {
            snapshot
                .root_rows
                .contains_key(&NodeKey::new(target_scope.clone(), to.clone()))
                || snapshot
                    .root_rows
                    .contains_key(&NodeKey::global(to.clone()))
        };
        if collision {
            return Err(Diagnostic::new(
                DiagnosticCode::DUPLICATE_ID,
                Severity::Error,
                definition_row.definition().clone(),
                definition_row.revision().to_owned(),
            )
            .with_field("id"));
        }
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
            if usage.scope() != &target_scope {
                continue;
            }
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

fn root_ambiguity_diagnostic(snapshot: &SemanticSnapshot, key: &NodeKey) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::new("project_model.ref.root_ambiguous"),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field("id");
    for row in snapshot.duplicate_root_rows(key) {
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
    plan_reference_repair_in(snapshot, &SymbolScope::Global, from, to)
}

pub fn plan_reference_repair_in(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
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
    let from_key = NodeKey::new(scope.clone(), from.clone());
    if snapshot.duplicate_roots.contains_key(&from_key) {
        return Err(root_ambiguity_diagnostic(snapshot, &from_key));
    }
    if snapshot
        .root_rows
        .get(&from_key)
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
    if scope.is_global()
        && snapshot
            .root_rows
            .keys()
            .any(|key| key.id() == to && !key.scope().is_global())
    {
        return Err(Diagnostic::new(
            DiagnosticCode::DUPLICATE_ID,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("id")
        .with_expected("an absent local id"));
    }
    let to_key = NodeKey::new(scope.clone(), to.clone());
    if snapshot.duplicate_roots.contains_key(&to_key) {
        return Err(root_ambiguity_diagnostic(snapshot, &to_key));
    }
    if !snapshot
        .root_rows
        .get(&to_key)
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
        let source_scope = classify_path(path).0;
        if !scope.is_global() && &source_scope != scope {
            continue;
        }
        if scope.is_global()
            && !source_scope.is_global()
            && snapshot
                .root_rows
                .contains_key(&NodeKey::new(source_scope.clone(), from.clone()))
        {
            continue;
        }
        for usage in usages {
            let Some(range) = reference_id_range(&usage.target, &usage.segments, from, &[], None)
            else {
                continue;
            };
            if text.get(range.clone()) != Some(from.as_str()) {
                continue;
            }
            let repaired = repaired_target(&usage.target, to);
            if let Err(error) = resolve_in_scope(snapshot, &source_scope, &repaired) {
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
    use crate::contracts::{
        CreativeDefaults, DiagnosticCode, SemanticSnapshot, SemanticUpdate, SourceFile, SymbolId,
        SymbolScope, Target,
    };

    use super::{
        CompletionItem, CompletionQuery, RenameSubject, RepairAction, SearchForms, code_actions,
        complete, plan_rename_in,
    };

    fn snapshot_with_entities(entries: &[(&str, &str, &str)]) -> SemanticSnapshot {
        let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
        for (id, name, extra) in entries {
            let xml = format!(
                "<entity id=\"{id}\" kind=\"character\" name=\"{name}\">{extra}<variant id=\"default\" name=\"Base\"><desc>Base</desc></variant></entity>\n"
            );
            update = update.with_file(parse_source(
                SourceFile::new(
                    format!("entities/{id}.xml"),
                    "rev-1".to_owned(),
                    Arc::from(xml.as_bytes()),
                ),
                None,
            ));
        }
        update_snapshot(None, update)
    }

    fn completion_addresses(
        snapshot: &SemanticSnapshot,
        query: &str,
        recency: &[String],
    ) -> Vec<String> {
        let source = format!("@{{{query}");
        let items = complete(
            snapshot,
            CompletionQuery::new(&source, source.len(), 50).with_recency(recency),
        );
        items
            .into_iter()
            .map(|item| item.canonical_address().to_owned())
            .collect()
    }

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
    fn top_level_search_reaches_variants_and_media_by_tier() {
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
            vec!["hero/default", "hero"]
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
        assert_eq!(addresses, vec!["hero/elder", "elder-hall"]);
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
    fn search_matches_every_tier_in_order() {
        let snapshot = snapshot_with_entities(&[
            ("exact", "Lin", ""),
            ("prefix", "Lin Xiao", ""),
            ("pinyin", "临", ""),
            ("substring", "Berlin", ""),
            ("boundary", "阿林", ""),
            ("fuzzy", "Lion", ""),
            ("detail", "明月", "<summary>lin family</summary>"),
        ]);
        assert_eq!(
            completion_addresses(&snapshot, "lin", &[]),
            vec![
                "exact",
                "prefix",
                "pinyin",
                "substring",
                "boundary",
                "fuzzy",
                "detail"
            ]
        );
    }

    #[test]
    fn exact_alias_and_id_rank_at_the_top_tier() {
        let snapshot = snapshot_with_entities(&[
            ("hero", "主角", "<alias>lin</alias>"),
            ("villain", "反派", "<alias>lin</alias>"),
        ]);
        let addresses = completion_addresses(&snapshot, "lin", &[]);
        assert_eq!(addresses.len(), 2);
        assert_eq!(completion_addresses(&snapshot, "hero", &[])[0], "hero");
    }

    #[test]
    fn prefix_match_does_not_hide_chinese_substring_match() {
        let snapshot =
            snapshot_with_entities(&[("xiao-cloud", "霄云", ""), ("linxiao", "林霄", "")]);
        let addresses = completion_addresses(&snapshot, "霄", &[]);
        assert_eq!(addresses, vec!["xiao-cloud", "linxiao"]);
    }

    #[test]
    fn direct_chinese_characters_outrank_converted_pinyin_homophones() {
        let snapshot = snapshot_with_entities(&[
            ("linxiao", "林霄", ""),
            ("xiaoyu", "小雨", ""),
            ("yunxiao", "云晓", ""),
        ]);
        let source = "@{霄";
        let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 20));
        let addresses = items
            .iter()
            .map(CompletionItem::canonical_address)
            .collect::<Vec<_>>();
        assert_eq!(addresses, vec!["linxiao", "xiaoyu", "yunxiao"]);
        assert!(!items[0].pinyin_only());
        assert!(items[1].pinyin_only());
        assert!(items[2].pinyin_only());
        assert!(items[0].score() > items[1].score());
        assert!(items[1].score() > items[2].score());

        let snapshot = snapshot_with_entities(&[("linlin", "林临", ""), ("lin", "林", "")]);
        let source = "@{临";
        let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 20));
        let addresses = items
            .iter()
            .map(CompletionItem::canonical_address)
            .collect::<Vec<_>>();
        assert_eq!(addresses, vec!["linlin", "lin"]);
        assert!(!items[0].pinyin_only());
        assert!(items[1].pinyin_only());
    }

    #[test]
    fn pinyin_matches_at_syllable_boundaries_and_initials() {
        let snapshot = snapshot_with_entities(&[("linxiaoyu", "林霄雨", "")]);
        for query in ["xiao", "xiaoyu", "lxy", "xy"] {
            let source = format!("@{{{query}");
            let items = complete(&snapshot, CompletionQuery::new(&source, source.len(), 20));
            assert_eq!(
                items.first().map(CompletionItem::canonical_address),
                Some("linxiaoyu"),
                "{query}"
            );
            assert!(items[0].matched().pinyin() || items[0].matched().initials());
            assert!(items[0].pinyin_only());
            assert!(items[0].match_ranges().is_empty());
        }
    }

    #[test]
    fn mixed_and_homophone_queries_match_candidate_pinyin() {
        let snapshot = snapshot_with_entities(&[("linxiao", "林霄", "")]);
        for query in ["lin霄", "临霄"] {
            let source = format!("@{{{query}");
            let items = complete(&snapshot, CompletionQuery::new(&source, source.len(), 20));
            assert_eq!(
                items.first().map(CompletionItem::canonical_address),
                Some("linxiao"),
                "{query}"
            );
            assert!(items[0].pinyin_only());
            assert!(items[0].match_ranges().is_empty());
        }
    }

    #[test]
    fn heteronyms_are_indexed_and_alternative_forms_are_capped() {
        let snapshot = snapshot_with_entities(&[("huan", "还", "")]);
        for query in ["hai", "huan", "fu"] {
            assert_eq!(
                completion_addresses(&snapshot, query, &[])
                    .first()
                    .map(String::as_str),
                Some("huan"),
                "{query}"
            );
        }
        let forms = SearchForms::for_candidate("还还还还", &[], "", None);
        assert_eq!(forms.pinyin_forms.len(), 8);
        assert_eq!(&forms.pinyin()[..3], "hai");
    }

    #[test]
    fn recency_breaks_ties_and_leads_the_empty_query() {
        let snapshot = snapshot_with_entities(&[("xx", "Xx", ""), ("xy", "Xy", "")]);
        assert_eq!(
            completion_addresses(&snapshot, "x", &["xy".to_owned(), "xx".to_owned()]),
            vec!["xy", "xx"]
        );
        assert_eq!(
            completion_addresses(&snapshot, "", &["xy".to_owned(), "xx".to_owned()]),
            vec!["xy", "xx"]
        );
    }

    #[test]
    fn empty_query_orders_by_pinyin_then_name() {
        let snapshot = snapshot_with_entities(&[("zhang", "张", ""), ("bai", "白", "")]);
        assert_eq!(
            completion_addresses(&snapshot, "", &[]),
            vec!["bai", "zhang"]
        );
        assert_eq!(
            completion_addresses(&snapshot, "", &["zhang".to_owned()]),
            vec!["zhang", "bai"]
        );
    }

    #[test]
    fn completion_reports_label_ranges_and_pinyin_only_matches() {
        let snapshot = snapshot_with_entities(&[("linxiao", "林霄", ""), ("alpha", "Alpha", "")]);
        let source = "@{霄";
        let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 20));
        assert_eq!(items[0].canonical_address(), "linxiao");
        assert_eq!(items[0].match_ranges(), &[1usize..2]);
        assert!(!items[0].pinyin_only());

        let source = "@{lin";
        let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 20));
        assert_eq!(items[0].canonical_address(), "linxiao");
        assert!(items[0].match_ranges().is_empty());
        assert!(items[0].pinyin_only());
        assert!(items[0].matched().pinyin());

        let source = "@{apa";
        let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 20));
        assert_eq!(items[0].canonical_address(), "alpha");
        assert_eq!(items[0].match_ranges(), &[0usize..1, 2..3, 4..5]);
    }

    #[test]
    fn anchor_selector_completes_for_entities_and_variants_only() {
        let snapshot = snapshot();
        assert_eq!(
            completion_addresses(&snapshot, "hero#", &[]),
            [
                "hero#name",
                "hero#summary",
                "hero#desc",
                "hero#anchor",
                "hero#image"
            ]
        );
        assert_eq!(
            completion_addresses(&snapshot, "hero/elder#an", &[]),
            ["hero/elder#anchor"]
        );
        assert!(completion_addresses(&snapshot, "hero/default/front#an", &[]).is_empty());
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

    #[test]
    fn code_actions_ignores_unrelated_file_with_matching_byte_range() -> Result<(), String> {
        let entity = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Default\"><desc>Default</desc></variant><variant id=\"rain\" name=\"Rain\"><desc>Rain</desc></variant></entity>\n";
        let broken_node = "<image-gen id=\"shota\" name=\"Shot A\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{hero/raen}</prompt></image-gen>\n";
        let valid_node = "<image-gen id=\"shotb\" name=\"Shot B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{hero/rain}</prompt></image-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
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
                        "canvases/main/nodes/shota.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(broken_node.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/main/nodes/shotb.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(valid_node.as_bytes()),
                    ),
                    None,
                )),
        );
        let diagnostic = snapshot
            .diagnostics("canvases/main/nodes/shota.xml")
            .iter()
            .find(|item| item.code() == DiagnosticCode::new("project_model.ref.member_missing"))
            .ok_or_else(|| {
                format!(
                    "missing member_missing diagnostic: {:?}",
                    snapshot.diagnostics("canvases/main/nodes/shota.xml")
                )
            })?;
        let repairs = code_actions(&snapshot, diagnostic);
        assert!(!repairs.is_empty());
        assert!(
            repairs
                .iter()
                .flat_map(|repair| repair.edits.iter())
                .all(|edit| edit.path == "canvases/main/nodes/shota.xml")
        );
        Ok(())
    }

    #[test]
    fn member_retarget_repairs_does_not_suggest_member_from_other_canvas() -> Result<(), String> {
        let alpha_clip = "<video-gen id=\"clip\" name=\"Clip A\"><params provider=\"studio\" model=\"video-preview\" /><prompt>Alpha</prompt><markers><marker id=\"intro\" name=\"Intro\" t=\"1s\" /></markers></video-gen>\n";
        let beta_clip = "<video-gen id=\"clip\" name=\"Clip B\"><params provider=\"studio\" model=\"video-preview\" /><prompt>Beta</prompt><markers><marker id=\"outro\" name=\"Outro\" t=\"2s\" /></markers></video-gen>\n";
        let alpha_shot = "<image-gen id=\"shot\" name=\"Shot\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{clip/outr}</prompt></image-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_defaults(CreativeDefaults::default())
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/alpha/nodes/clip.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(alpha_clip.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/beta/nodes/clip.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(beta_clip.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/alpha/nodes/shot.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(alpha_shot.as_bytes()),
                    ),
                    None,
                )),
        );
        let diagnostic = snapshot
            .diagnostics("canvases/alpha/nodes/shot.xml")
            .iter()
            .find(|item| item.code() == DiagnosticCode::new("project_model.ref.member_missing"))
            .ok_or_else(|| "missing member_missing diagnostic".to_owned())?;
        let repairs = code_actions(&snapshot, diagnostic);
        assert!(!repairs.iter().any(|repair| {
            matches!(
                &repair.action,
                RepairAction::RetargetMember { to, .. } if to.as_str() == "outro"
            )
        }));
        Ok(())
    }

    #[test]
    fn plan_rename_in_allows_noop_member_rename() -> Result<(), String> {
        let entity = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Default\"><desc>Default</desc></variant><variant id=\"rain\" name=\"Rain\"><desc>Rain</desc></variant></entity>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_defaults(CreativeDefaults::default())
                .with_file(parse_source(
                    SourceFile::new(
                        "entities/hero.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(entity.as_bytes()),
                    ),
                    None,
                )),
        );
        let target = Target::parse("hero/rain").map_err(|error| format!("{error:?}"))?;
        let to = SymbolId::parse("rain").map_err(|error| format!("{error:?}"))?;
        let plan = plan_rename_in(
            &snapshot,
            &SymbolScope::Global,
            &RenameSubject::Reference(target),
            &to,
        )
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(plan.to(), &to);
        assert!(!plan.files.is_empty());
        Ok(())
    }
}
