use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels, RenderOnce, Role,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, StyledText,
    TestSupportExt as _, TextStyle, UniformListScrollHandle, Window, div, uniform_list,
};
use project_model::{
    CompletionItem, CompletionQuery, EntityKind, ResolvedTarget, SearchForms, SearchMatcher,
    SearchQuery, SemanticSnapshot, SelectorLabel, SelectorValue, SymbolCategory, SymbolId,
    SymbolScope, Target, resolve_in_scope,
};
use rich_text::{
    ReferenceCatalog, ReferenceCategory, ReferenceDisplay, ReferenceDisposition, ReferenceSpan,
};
use rust_i18n::t;
use serde_json::{Map, Value};
use theme::{AppTheme, Elevation, FocusRingPlacement, TypographyRole};

use super::icons::{Concept, concept};
use super::scroll_region::contain_vertical_scroll;
use super::{
    IconButton, Row, StatusTone, action_button_sized, shortcut_keycap, typography,
};
use crate::builtin_names::{
    builtin_skill_description, builtin_skill_name, builtin_template_description,
    builtin_template_name,
};

pub const MENTION_LIMIT: usize = 200;

const RECENT_MENTION_LIMIT: usize = 20;

thread_local! {
    static RECENT_MENTIONS: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
}

pub fn recent_mentions(project_id: &str) -> Vec<String> {
    RECENT_MENTIONS.with(|recent| recent.borrow().get(project_id).cloned().unwrap_or_default())
}

pub fn record_recent_mention(project_id: &str, address: &str) {
    RECENT_MENTIONS.with(|recent| {
        let mut recent = recent.borrow_mut();
        let entries = recent.entry(project_id.to_owned()).or_default();
        entries.retain(|entry| entry != address);
        entries.insert(0, address.to_owned());
        entries.truncate(RECENT_MENTION_LIMIT);
    });
}

pub fn mention_page_size(window: &Window, cx: &App) -> usize {
    let theme = cx.global::<AppTheme>();
    let row_height = theme
        .style
        .size_metrics(theme.style.default_size)
        .list_row_height;
    let viewport_height = window.viewport_size().height * 0.4;
    let rows = (viewport_height / row_height).floor() as usize;
    rows.max(1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MentionCandidateKind {
    Symbol(SymbolCategory),
    Category {
        scope: &'static str,
    },
    Template {
        id: String,
        kind: app::TemplateKind,
        scope: app::TemplateScope,
    },
    Skill {
        name: String,
        builtin: bool,
    },
    PluginCommand {
        command: String,
        plugin_name: String,
    },
    CanvasOutput {
        reference: app::MentionCandidateRef,
    },
    CanvasFile {
        path: app::WorkspacePath,
    },
    CanvasImage {
        path: String,
    },
    AssetFile {
        reference: app::MentionCandidateRef,
    },
    AssetDirectory {
        path: app::AssetPath,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate {
    label: String,
    address: String,
    insert_text: String,
    preview: String,
    category: SymbolCategory,
    kind: MentionCandidateKind,
    child_count: usize,
    has_selectors: bool,
    parent_label: Option<String>,
    is_selector: bool,
    match_ranges: Vec<Range<usize>>,
    pinyin_only: bool,
}

#[cfg(test)]
impl MentionCandidate {
    pub(crate) fn template_fixture(
        id: &str,
        kind: app::TemplateKind,
        scope: app::TemplateScope,
    ) -> Self {
        Self {
            label: id.to_owned(),
            address: format!("template:{id}"),
            insert_text: format!("@template:{id}"),
            preview: String::new(),
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::Template {
                id: id.to_owned(),
                kind,
                scope,
            },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub(crate) fn symbol_fixture(label: &str, address: &str) -> Self {
        Self {
            label: label.to_owned(),
            address: address.to_owned(),
            insert_text: format!("@{{{address}}}"),
            preview: String::new(),
            category: SymbolCategory::Entity,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
            child_count: 0,
            has_selectors: true,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }
}

fn selector_preview(selector: &str) -> Option<String> {
    match selector {
        "name" => Some(t!("doc.mention.selector.name").into_owned()),
        "summary" => Some(t!("doc.mention.selector.summary").into_owned()),
        "desc" => Some(t!("doc.mention.selector.desc").into_owned()),
        "anchor" => Some(t!("design.mention.selector.anchor").into_owned()),
        "image" => Some(t!("doc.mention.selector.image").into_owned()),
        "output" => Some(t!("doc.mention.selector.output").into_owned()),
        "first" => Some(t!("doc.mention.selector.first").into_owned()),
        "last" => Some(t!("doc.mention.selector.last").into_owned()),
        "t=" => Some(t!("doc.mention.selector.time_template").into_owned()),
        "f=" => Some(t!("doc.mention.selector.frame_template").into_owned()),
        "at=" => Some(t!("doc.mention.selector.ratio_template").into_owned()),
        _ => None,
    }
}

fn ancestor_display_label(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    address: &str,
) -> Option<String> {
    let segments = address.split('/').collect::<Vec<_>>();
    if segments.len() <= 1 {
        return None;
    }
    let mut labels = Vec::with_capacity(segments.len() - 1);
    let mut prefix = String::new();
    for segment in &segments[..segments.len() - 1] {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        let label = snapshot
            .resolve_row_in_scope(scope, &prefix)
            .map(|row| row.display_name().to_owned())
            .unwrap_or_else(|| (*segment).to_owned());
        labels.push(label);
    }
    Some(labels.join(" / "))
}

fn display_path_names(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    address: &str,
) -> Option<String> {
    let segments = address
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if segments.is_empty() {
        return None;
    }
    let mut labels = Vec::with_capacity(segments.len());
    let mut prefix = String::new();
    for segment in segments {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        let label = snapshot
            .resolve_row_in_scope(scope, &prefix)
            .map(|row| row.display_name().to_owned())
            .unwrap_or_else(|| segment.to_owned());
        labels.push(label);
    }
    Some(labels.join(" / "))
}

fn children_count(snapshot: &SemanticSnapshot, scope: &SymbolScope, address: &str) -> usize {
    snapshot
        .children_of_in(scope, address)
        .or_else(|| snapshot.children_of(address))
        .map_or(0, |children| children.len())
}

impl MentionCandidate {
    pub fn from_completion(item: &CompletionItem) -> Self {
        let is_selector = item.canonical_address().contains('#') && item.label().starts_with('#');
        let preview = if is_selector {
            item.label()
                .strip_prefix('#')
                .and_then(selector_preview)
                .unwrap_or_else(|| item.preview().to_owned())
        } else {
            item.preview().to_owned()
        };
        let has_selectors = !is_selector && item.category() != SymbolCategory::Project;
        Self {
            label: item.label().to_owned(),
            address: item.canonical_address().to_owned(),
            insert_text: item.insert_text().to_owned(),
            preview,
            category: item.category(),
            kind: MentionCandidateKind::Symbol(item.category()),
            child_count: 0,
            has_selectors,
            parent_label: None,
            is_selector,
            match_ranges: item.match_ranges().to_vec(),
            pinyin_only: item.pinyin_only(),
        }
    }

    fn from_completion_with_context(
        snapshot: &SemanticSnapshot,
        scope: &SymbolScope,
        item: &CompletionItem,
        top_level_query: bool,
    ) -> Self {
        let mut candidate = Self::from_completion(item);
        if candidate.is_selector {
            return candidate;
        }
        let address = item.canonical_address();
        candidate.child_count = children_count(snapshot, scope, address);
        if top_level_query && address.contains('/') {
            candidate.parent_label = ancestor_display_label(snapshot, scope, address);
        }
        candidate
    }

    pub fn category_entry(
        scope: &'static str,
        label: impl Into<String>,
        address: impl Into<String>,
        preview: impl Into<String>,
    ) -> Self {
        let address = address.into();
        Self {
            label: label.into(),
            insert_text: format!("@{scope}:"),
            address,
            preview: preview.into(),
            category: SymbolCategory::Project,
            kind: MentionCandidateKind::Category { scope },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub fn from_template(entry: &app::TemplateEntry) -> Self {
        let id = entry.id().to_owned();
        let (label, preview) = if entry.scope() == app::TemplateScope::Builtin {
            (
                builtin_template_name(&id, entry.display_name()),
                builtin_template_description(&id, entry.description()),
            )
        } else {
            (
                entry.display_name().to_owned(),
                entry.description().to_owned(),
            )
        };
        Self {
            label,
            address: format!("template:{id}"),
            insert_text: format!("@template:{id}"),
            preview,
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::Template {
                id,
                kind: entry.kind(),
                scope: entry.scope(),
            },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub fn from_skill(entry: &app::SkillEntry) -> Self {
        let builtin = entry.location.starts_with("builtin://");
        let (label, preview) = if builtin {
            (
                builtin_skill_name(&entry.name, &entry.display_name),
                builtin_skill_description(&entry.name, &entry.description),
            )
        } else {
            (entry.display_name.clone(), entry.description.clone())
        };
        Self {
            label,
            address: format!("skill:{}", entry.name),
            insert_text: format!("/skill:{} ", entry.name),
            preview,
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::Skill {
                name: entry.name.clone(),
                builtin,
            },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub fn from_plugin_command(
        label: impl Into<String>,
        command: impl Into<String>,
        description: impl Into<String>,
        plugin_name: impl Into<String>,
    ) -> Self {
        let command = command.into();
        Self {
            label: label.into(),
            address: command.clone(),
            insert_text: format!("{command} "),
            preview: description.into(),
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::PluginCommand {
                command,
                plugin_name: plugin_name.into(),
            },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub fn canvas_image(label: impl Into<String>, path: impl Into<String>) -> Self {
        let path = path.into();
        let target = Target::media(path.clone());
        Self {
            label: label.into(),
            address: target.as_str().to_owned(),
            insert_text: target.as_braced(),
            preview: path.clone(),
            category: SymbolCategory::Media,
            kind: MentionCandidateKind::CanvasImage { path },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    pub fn with_match(mut self, match_ranges: Vec<Range<usize>>, pinyin_only: bool) -> Self {
        self.match_ranges = match_ranges;
        self.pinyin_only = pinyin_only;
        self
    }

    pub fn description_only(snapshot: &SemanticSnapshot, candidate: &Self) -> Option<Self> {
        if candidate.is_selector
            || !matches!(
                candidate.kind(),
                MentionCandidateKind::Symbol(SymbolCategory::Entity | SymbolCategory::Variant)
            )
        {
            return None;
        }
        let row = snapshot.resolve_row(candidate.address())?;
        if !matches!(
            row.category(),
            SymbolCategory::Entity | SymbolCategory::Variant
        ) || row.entity_kind()? == EntityKind::Voice
        {
            return None;
        }
        let target = Target::parse(candidate.address())
            .ok()?
            .with_selector(SelectorValue::Desc);
        Some(Self {
            label: t!(
                "doc.mention.description_only.label",
                name = candidate.label()
            )
            .into_owned(),
            address: target.as_str().to_owned(),
            insert_text: target.as_braced(),
            preview: t!("doc.mention.description_only.hint").into_owned(),
            category: candidate.category(),
            kind: candidate.kind().clone(),
            child_count: 0,
            has_selectors: false,
            parent_label: candidate.parent_label().map(str::to_owned),
            is_selector: false,
            match_ranges: candidate.match_ranges().to_vec(),
            pinyin_only: candidate.pinyin_only(),
        })
    }

    pub fn from_app_candidate(item: &app::MentionCandidate) -> Option<Self> {
        let detail = item.detail().unwrap_or_default().to_owned();
        match item.reference() {
            app::MentionCandidateRef::CanvasOutput {
                canvas,
                node,
                output_id,
            } => {
                let address = match output_id {
                    Some(output) => format!("canvas:{}#{}/{}", canvas.as_str(), node, output),
                    None => format!("canvas:{}#{}", canvas.as_str(), node),
                };
                Some(Self {
                    label: item.label().to_owned(),
                    address,
                    insert_text: item.label().to_owned(),
                    preview: detail,
                    category: SymbolCategory::GenerationNode,
                    kind: MentionCandidateKind::CanvasOutput {
                        reference: item.reference().clone(),
                    },
                    child_count: 0,
                    has_selectors: false,
                    parent_label: None,
                    is_selector: false,
                    match_ranges: Vec::new(),
                    pinyin_only: false,
                })
            }
            app::MentionCandidateRef::CanvasFile { path } => Some(Self {
                label: item.label().to_owned(),
                address: format!("canvas:{}", path.as_str()),
                insert_text: format!("@canvas:{}", path.as_str()),
                preview: detail,
                category: SymbolCategory::Project,
                kind: MentionCandidateKind::CanvasFile { path: path.clone() },
                child_count: 0,
                has_selectors: false,
                parent_label: None,
                is_selector: false,
                match_ranges: Vec::new(),
                pinyin_only: false,
            }),
            app::MentionCandidateRef::AssetFile { path } => Some(Self {
                label: item.label().to_owned(),
                address: format!("asset:{}", path.as_str()),
                insert_text: item.label().to_owned(),
                preview: detail,
                category: SymbolCategory::Media,
                kind: MentionCandidateKind::AssetFile {
                    reference: item.reference().clone(),
                },
                child_count: 0,
                has_selectors: false,
                parent_label: None,
                is_selector: false,
                match_ranges: Vec::new(),
                pinyin_only: false,
            }),
            app::MentionCandidateRef::AssetDirectory { path } => Some(Self {
                label: item.label().to_owned(),
                address: format!("asset:{}", path.as_str()),
                insert_text: format!("@asset:{}/", path.as_str()),
                preview: detail,
                category: SymbolCategory::Project,
                kind: MentionCandidateKind::AssetDirectory { path: path.clone() },
                child_count: 0,
                has_selectors: false,
                parent_label: None,
                is_selector: false,
                match_ranges: Vec::new(),
                pinyin_only: false,
            }),
            app::MentionCandidateRef::Template { id, kind, scope } => {
                let builtin = *scope == app::TemplateScope::Builtin;
                Some(Self {
                    label: if builtin {
                        builtin_template_name(id, &detail)
                    } else {
                        detail.clone()
                    },
                    address: format!("template:{id}"),
                    insert_text: format!("@template:{id}"),
                    preview: if builtin {
                        builtin_template_description(id, &detail)
                    } else {
                        detail
                    },
                    category: SymbolCategory::Document,
                    kind: MentionCandidateKind::Template {
                        id: id.clone(),
                        kind: *kind,
                        scope: *scope,
                    },
                    child_count: 0,
                    has_selectors: false,
                    parent_label: None,
                    is_selector: false,
                    match_ranges: Vec::new(),
                    pinyin_only: false,
                })
            }
            _ => None,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn insert_text(&self) -> &str {
        &self.insert_text
    }

    pub fn preview(&self) -> &str {
        &self.preview
    }

    pub fn category(&self) -> SymbolCategory {
        self.category
    }

    pub fn kind(&self) -> &MentionCandidateKind {
        &self.kind
    }

    pub fn child_count(&self) -> usize {
        self.child_count
    }

    pub fn has_selectors(&self) -> bool {
        self.has_selectors
    }

    pub fn parent_label(&self) -> Option<&str> {
        self.parent_label.as_deref()
    }

    pub fn is_selector(&self) -> bool {
        self.is_selector
    }

    pub fn match_ranges(&self) -> &[Range<usize>] {
        &self.match_ranges
    }

    pub fn pinyin_only(&self) -> bool {
        self.pinyin_only
    }

    pub fn accessibility_label(&self) -> String {
        match &self.kind {
            MentionCandidateKind::PluginCommand {
                command,
                plugin_name,
            } => format!(
                "{} {} {} {}",
                candidate_kind_label(&self.kind),
                self.label,
                command,
                plugin_name
            ),
            _ => format!("{} {}", candidate_kind_label(&self.kind), self.label),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionAcceptance {
    range: Range<usize>,
    text: String,
    address: Option<String>,
}

impl MentionAcceptance {
    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReopenedMention {
    acceptance: MentionAcceptance,
    restore_text: String,
    restore_start: usize,
}

impl ReopenedMention {
    pub fn acceptance(&self) -> &MentionAcceptance {
        &self.acceptance
    }

    pub fn restore_text(&self) -> &str {
        &self.restore_text
    }

    pub fn restore_start(&self) -> usize {
        self.restore_start
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ReopenRestore {
    restore_start: usize,
    restore_text: String,
}

pub fn mention_refinement_marker(key: &str, shift: bool) -> Option<char> {
    if key == "/" || key == "slash" {
        Some('/')
    } else if key == "#" || (key == "3" && shift) {
        Some('#')
    } else {
        None
    }
}

fn mention_query_body<'a>(source: &'a str, cursor: usize) -> Option<&'a str> {
    let before = source.get(..cursor)?;
    let mut search_end = before.len();
    while let Some(found) = before[..search_end].rfind("@{") {
        if found > 0 && before.as_bytes().get(found - 1) == Some(&b'\\') {
            search_end = found;
            continue;
        }
        let after = before.get(found + 2..)?;
        if after.contains('\n') || after.contains('}') {
            search_end = found;
            continue;
        }
        return Some(after);
    }
    let trimmed = before.trim_end_matches(|character: char| character != '@');
    if trimmed.is_empty() {
        return None;
    }
    let at = trimmed.len() - 1;
    if at > 0 && before.as_bytes().get(at - 1) == Some(&b'\\') {
        return None;
    }
    before.get(at + 1..)
}

fn filter_segment_is_empty(body: &str) -> bool {
    if let Some((_, filter)) = body.rsplit_once('#') {
        filter.is_empty()
    } else if let Some((_, filter)) = body.rsplit_once('/') {
        filter.is_empty()
    } else {
        body.is_empty()
    }
}

struct MentionNavigation {
    breadcrumb: Option<SharedString>,
    step_back: Option<MentionAcceptance>,
    can_step_back_on_left: bool,
}

fn mention_navigation(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    body: &str,
    range: &Range<usize>,
) -> MentionNavigation {
    if let Some((address, _)) = body.split_once('#') {
        let breadcrumb = display_path_names(snapshot, scope, address)
            .map(|names| SharedString::from(format!("{names} · #")));
        let step_back = Target::parse(address).ok().and_then(|target| {
            resolve_in_scope(snapshot, scope, &target).ok()?;
            let text = if children_count(snapshot, scope, address) > 0 {
                format!("@{{{address}/")
            } else if let Some((parent, _)) = address.rsplit_once('/') {
                format!("@{{{parent}/")
            } else {
                "@{".to_owned()
            };
            Some(MentionAcceptance {
                range: range.clone(),
                text,
                address: None,
            })
        });
        let can_step_back_on_left = step_back.is_some() && filter_segment_is_empty(body);
        return MentionNavigation {
            breadcrumb,
            step_back,
            can_step_back_on_left,
        };
    }
    let (parent, _) = match body.rsplit_once('/') {
        Some((parent, prefix)) => (parent, prefix),
        None => ("", body),
    };
    if parent.is_empty() {
        return MentionNavigation {
            breadcrumb: None,
            step_back: None,
            can_step_back_on_left: false,
        };
    }
    let breadcrumb = display_path_names(snapshot, scope, parent).map(SharedString::from);
    let text = if let Some((grandparent, _)) = parent.rsplit_once('/') {
        format!("@{{{grandparent}/")
    } else {
        "@{".to_owned()
    };
    MentionNavigation {
        breadcrumb,
        step_back: Some(MentionAcceptance {
            range: range.clone(),
            text,
            address: None,
        }),
        can_step_back_on_left: filter_segment_is_empty(body),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionState {
    candidates: Vec<MentionCandidate>,
    selected: usize,
    range: Range<usize>,
    breadcrumb: Option<SharedString>,
    step_back: Option<MentionAcceptance>,
    can_step_back_on_left: bool,
    reopen_restore: Option<ReopenRestore>,
}

impl MentionState {
    pub fn refresh(&mut self, candidates: Vec<MentionCandidate>, range: Range<usize>) {
        self.refresh_with_navigation(candidates, range, None, None, false);
    }

    pub fn refresh_with_breadcrumb(
        &mut self,
        candidates: Vec<MentionCandidate>,
        range: Range<usize>,
        breadcrumb: Option<SharedString>,
    ) {
        self.refresh_with_navigation(candidates, range, breadcrumb, None, false);
    }

    pub fn refresh_with_navigation(
        &mut self,
        candidates: Vec<MentionCandidate>,
        range: Range<usize>,
        breadcrumb: Option<SharedString>,
        step_back: Option<MentionAcceptance>,
        can_step_back_on_left: bool,
    ) {
        if self
            .reopen_restore
            .as_ref()
            .is_some_and(|restore| restore.restore_start != range.start)
        {
            self.reopen_restore = None;
        }
        self.candidates = candidates.into_iter().take(MENTION_LIMIT).collect();
        self.range = range;
        self.breadcrumb = breadcrumb;
        self.step_back = step_back;
        self.can_step_back_on_left = can_step_back_on_left;
        if self.selected >= self.candidates.len() {
            self.selected = 0;
        }
    }

    pub fn breadcrumb(&self) -> Option<&SharedString> {
        self.breadcrumb.as_ref()
    }

    pub fn step_back(&self) -> Option<MentionAcceptance> {
        self.step_back.clone()
    }

    pub fn can_step_back_on_left(&self) -> bool {
        self.can_step_back_on_left
    }

    pub fn set_reopen_restore(&mut self, restore_start: usize, restore_text: String) {
        self.reopen_restore = Some(ReopenRestore {
            restore_start,
            restore_text,
        });
    }

    pub fn escape_restore(&self) -> Option<MentionAcceptance> {
        let restore = self.reopen_restore.as_ref()?;
        (restore.restore_start == self.range.start).then(|| MentionAcceptance {
            range: self.range.clone(),
            text: restore.restore_text.clone(),
            address: None,
        })
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn clear(&mut self) {
        self.candidates.clear();
        self.selected = 0;
        self.range = 0..0;
        self.breadcrumb = None;
        self.step_back = None;
        self.can_step_back_on_left = false;
        self.reopen_restore = None;
    }

    pub fn is_active(&self) -> bool {
        !self.candidates.is_empty()
    }

    pub fn candidates(&self) -> &[MentionCandidate] {
        &self.candidates
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> Option<&MentionCandidate> {
        self.candidates.get(self.selected)
    }

    pub fn select(&mut self, index: usize) {
        if index < self.candidates.len() {
            self.selected = index;
        }
    }

    pub fn move_up(&mut self) {
        if self.candidates.is_empty() {
            return;
        }
        self.selected = if self.selected == 0 {
            self.candidates.len() - 1
        } else {
            self.selected - 1
        };
    }

    pub fn move_down(&mut self) {
        if self.candidates.is_empty() {
            return;
        }
        self.selected = (self.selected + 1) % self.candidates.len();
    }

    pub fn move_page_up(&mut self, page: usize) {
        if self.candidates.is_empty() {
            return;
        }
        self.selected = self.selected.saturating_sub(page.max(1));
    }

    pub fn move_page_down(&mut self, page: usize) {
        if self.candidates.is_empty() {
            return;
        }
        self.selected = self
            .selected
            .saturating_add(page.max(1))
            .min(self.candidates.len() - 1);
    }

    pub fn move_to_first(&mut self) {
        if !self.candidates.is_empty() {
            self.selected = 0;
        }
    }

    pub fn move_to_last(&mut self) {
        if !self.candidates.is_empty() {
            self.selected = self.candidates.len() - 1;
        }
    }

    pub fn acceptance(&mut self) -> Option<MentionAcceptance> {
        let candidate = self.selected()?;
        let text = candidate.insert_text().to_owned();
        let address = candidate.address().to_owned();
        self.reopen_restore = None;
        Some(MentionAcceptance {
            range: self.range.clone(),
            text,
            address: Some(address),
        })
    }

    pub fn refinement_at(&self, index: usize, marker: char) -> Option<MentionAcceptance> {
        let candidate = self.candidates.get(index)?;
        if !matches!(candidate.kind(), MentionCandidateKind::Symbol(_)) {
            return None;
        }
        match marker {
            '/' if candidate.child_count() == 0 => return None,
            '#' if !candidate.has_selectors() => return None,
            '/' | '#' => {}
            _ => return None,
        }
        Some(MentionAcceptance {
            range: self.range.clone(),
            text: format!("@{{{}{marker}", candidate.address()),
            address: None,
        })
    }

    pub fn refinement(&self, marker: char) -> Option<MentionAcceptance> {
        self.refinement_at(self.selected, marker)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionCompletion {
    candidates: Vec<MentionCandidate>,
    range: Range<usize>,
    breadcrumb: Option<SharedString>,
    step_back: Option<MentionAcceptance>,
    can_step_back_on_left: bool,
}

impl MentionCompletion {
    pub fn candidates(&self) -> &[MentionCandidate] {
        &self.candidates
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn breadcrumb(&self) -> Option<&SharedString> {
        self.breadcrumb.as_ref()
    }

    pub fn step_back(&self) -> Option<MentionAcceptance> {
        self.step_back.clone()
    }

    pub fn can_step_back_on_left(&self) -> bool {
        self.can_step_back_on_left
    }
}

pub fn with_description_only(
    snapshot: &project_model::SemanticSnapshot,
    candidates: Vec<MentionCandidate>,
) -> Vec<MentionCandidate> {
    let mut expanded = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let description_only = MentionCandidate::description_only(snapshot, &candidate);
        expanded.push(candidate);
        if let Some(description_only) = description_only {
            expanded.push(description_only);
        }
    }
    expanded
}

pub fn without_document_references(candidates: Vec<MentionCandidate>) -> Vec<MentionCandidate> {
    candidates
        .into_iter()
        .filter(|candidate| {
            !matches!(
                candidate.kind(),
                MentionCandidateKind::Symbol(SymbolCategory::Document | SymbolCategory::Section)
            )
        })
        .collect()
}

pub fn completion(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
    cursor: usize,
) -> MentionCompletion {
    completion_with_recency(snapshot, source, cursor, &[])
}

pub fn completion_in_scope(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
    cursor: usize,
) -> MentionCompletion {
    completion_with_recency_in_scope(snapshot, scope, source, cursor, &[])
}

pub fn completion_with_recency(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
    cursor: usize,
    recency: &[String],
) -> MentionCompletion {
    completion_with_recency_in_scope(snapshot, &SymbolScope::Global, source, cursor, recency)
}

pub fn completion_with_recency_in_scope(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
    cursor: usize,
    recency: &[String],
) -> MentionCompletion {
    let items = project_model::complete_in_scope(
        snapshot,
        scope,
        CompletionQuery::new(source, cursor, MENTION_LIMIT).with_recency(recency),
    );
    let range = items
        .first()
        .map(|item| item.insertion_range().clone())
        .unwrap_or(0..cursor);
    let body = mention_query_body(source, cursor).unwrap_or("");
    let top_level_query = !body.contains('/');
    let candidates = items
        .iter()
        .map(|item| {
            MentionCandidate::from_completion_with_context(snapshot, scope, item, top_level_query)
        })
        .collect();
    let navigation = mention_navigation(snapshot, scope, body, &range);
    MentionCompletion {
        candidates,
        range,
        breadcrumb: navigation.breadcrumb,
        step_back: navigation.step_back,
        can_step_back_on_left: navigation.can_step_back_on_left,
    }
}

pub fn reopen_closed_chip_for_refinement(
    snapshot: &SemanticSnapshot,
    source: &str,
    cursor: usize,
    marker: char,
) -> Option<ReopenedMention> {
    reopen_closed_chip_for_refinement_in_scope(snapshot, &SymbolScope::Global, source, cursor, marker)
}

pub fn reopen_closed_chip_for_refinement_in_scope(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
    cursor: usize,
    marker: char,
) -> Option<ReopenedMention> {
    if !matches!(marker, '/' | '#') {
        return None;
    }
    if cursor > source.len() || !source.is_char_boundary(cursor) {
        return None;
    }
    let before = source.get(..cursor)?;
    if !before.ends_with('}') {
        return None;
    }
    let close = cursor.checked_sub(1)?;
    let open = {
        let mut search_end = close;
        loop {
            let found = before[..search_end].rfind("@{")?;
            if found > 0 && before.as_bytes().get(found - 1) == Some(&b'\\') {
                search_end = found;
                continue;
            }
            let inner = before.get(found + 2..close)?;
            if inner.contains('\n') || inner.contains('{') || inner.contains('}') {
                return None;
            }
            break found;
        }
    };
    let inner = before.get(open + 2..close)?;
    let base = inner.split_once('#').map_or(inner, |(base, _)| base);
    if base.is_empty() {
        return None;
    }
    let target = Target::parse(base).ok()?;
    let resolved = resolve_in_scope(snapshot, scope, &target).ok()?;
    match marker {
        '/' => {
            if children_count(snapshot, scope, resolved.address()) == 0 {
                return None;
            }
        }
        '#' => {
            if resolved.category() == SymbolCategory::Project {
                return None;
            }
        }
        _ => return None,
    }
    let restore_text = before.get(open..cursor)?.to_owned();
    Some(ReopenedMention {
        acceptance: MentionAcceptance {
            range: open..cursor,
            text: format!("@{{{}{marker}", resolved.address()),
            address: None,
        },
        restore_text,
        restore_start: open,
    })
}

pub fn apply_mention(
    editor: &gpui_kit::Entity<rich_text::RichTextEditor>,
    acceptance: &MentionAcceptance,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), rich_text::EditError> {
    editor.update(cx, |editor, cx| {
        editor.replace_caret_source_range(acceptance.range().clone(), acceptance.text(), window, cx)
    })
}

pub fn insert_reference(
    editor: &gpui_kit::Entity<rich_text::RichTextEditor>,
    address: &str,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), rich_text::EditError> {
    let caret = editor
        .read(cx)
        .caret_source()
        .ok_or(rich_text::EditError::InvalidEdit)?;
    let text = format!("@{{{address}}}");
    editor.update(cx, |editor, cx| {
        editor.replace_caret_source_range(caret.offset()..caret.offset(), &text, window, cx)
    })
}

pub fn apply_reference_edit(
    editor: &gpui_kit::Entity<rich_text::RichTextEditor>,
    expected: &str,
    replacement: &str,
    window: &mut Window,
    cx: &mut App,
) -> Result<bool, rich_text::EditError> {
    if editor.read(cx).is_composing() {
        return Ok(false);
    }
    if editor.read(cx).reference_at_caret().as_deref() != Some(expected) {
        return Ok(false);
    }
    if expected == replacement {
        return Ok(false);
    }
    editor.update(cx, |editor, cx| {
        editor.replace_reference_at_caret(replacement, window, cx)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceSelectorMode {
    FullAsset,
    DescriptionOnly,
    PrimaryImageOnly,
}

impl ReferenceSelectorMode {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::FullAsset => "workspace.inspector.reference_mode.full_asset",
            Self::DescriptionOnly => "workspace.inspector.reference_mode.desc_only",
            Self::PrimaryImageOnly => "workspace.inspector.reference_mode.image_only",
        }
    }

    pub fn from_reference(reference: &str) -> Self {
        let inner = reference
            .strip_prefix("@{")
            .and_then(|value| value.strip_suffix('}'))
            .or_else(|| reference.strip_prefix('@'))
            .unwrap_or(reference);
        if inner.ends_with("#desc") {
            Self::DescriptionOnly
        } else if inner.ends_with("#image") {
            Self::PrimaryImageOnly
        } else {
            Self::FullAsset
        }
    }
}

pub fn rewrite_reference_selector(reference: &str, mode: ReferenceSelectorMode) -> Option<String> {
    let (wrapped, inner) = if let Some(inner) = reference
        .strip_prefix("@{")
        .and_then(|value| value.strip_suffix('}'))
    {
        (true, inner)
    } else if let Some(inner) = reference.strip_prefix('@') {
        (false, inner)
    } else {
        return None;
    };
    let base = inner.split('#').next()?.trim();
    if base.is_empty() {
        return None;
    }
    let rewritten_inner = match mode {
        ReferenceSelectorMode::FullAsset => base.to_owned(),
        ReferenceSelectorMode::DescriptionOnly => format!("{base}#desc"),
        ReferenceSelectorMode::PrimaryImageOnly => format!("{base}#image"),
    };
    if wrapped {
        Some(format!("@{{{rewritten_inner}}}"))
    } else {
        Some(format!("@{rewritten_inner}"))
    }
}

pub fn switch_reference_selector_at_caret(
    editor: &gpui_kit::Entity<rich_text::RichTextEditor>,
    expected: &str,
    mode: ReferenceSelectorMode,
    window: &mut Window,
    cx: &mut App,
) -> Result<bool, rich_text::EditError> {
    let Some(replacement) = rewrite_reference_selector(expected, mode) else {
        return Ok(false);
    };
    apply_reference_edit(editor, expected, &replacement, window, cx)
}

pub fn reference_catalog(snapshot: &project_model::SemanticSnapshot) -> ReferenceCatalog {
    reference_catalog_for(snapshot, &[])
}

pub fn reference_catalog_for(
    snapshot: &project_model::SemanticSnapshot,
    sources: &[String],
) -> ReferenceCatalog {
    reference_catalog_for_canvas(snapshot, sources, None)
}

pub fn reference_catalog_for_canvas(
    snapshot: &project_model::SemanticSnapshot,
    sources: &[String],
    canvas: Option<&app::CanvasDocument>,
) -> ReferenceCatalog {
    reference_catalog_in_scope(snapshot, &SymbolScope::Global, sources, canvas)
}

pub fn reference_catalog_in_scope(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    sources: &[String],
    canvas: Option<&app::CanvasDocument>,
) -> ReferenceCatalog {
    let canvas_media_names = canvas_media_names(canvas);
    let mut spans = Vec::new();
    let mut seen = HashSet::new();
    for row in snapshot
        .symbols()
        .filter(|row| row.scope().is_global() || row.scope() == scope)
    {
        let source = format!("@{{{}}}", row.address());
        if !seen.insert(source.clone()) {
            continue;
        }
        let display = resolved_display_with_canvas(snapshot, scope, &source, &canvas_media_names)
            .unwrap_or_else(|| {
                ReferenceDisplay::new(row.display_name())
                    .category(reference_category(row.category()))
                    .accessibility_label(accessibility_label(row.category(), row.display_name()))
                    .interactive(true)
            });
        spans.push(ReferenceSpan::new(source, display));
    }
    for source in sources {
        if !seen.insert(source.clone()) {
            continue;
        }
        let display = resolved_display_with_canvas(snapshot, scope, source, &canvas_media_names)
            .unwrap_or_else(|| {
                let address = reference_source_address(source).unwrap_or(source);
                ReferenceDisplay::new(address)
                    .category(ReferenceCategory::Unknown)
                    .disposition(ReferenceDisposition::Broken)
                    .accessibility_label(invalid_reference_label(address))
                    .open_hint(t!("doc.reference.invalid_hint").into_owned())
                    .interactive(true)
            });
        spans.push(ReferenceSpan::new(source.clone(), display));
    }
    ReferenceCatalog::from_spans(spans)
}

fn canvas_media_names(canvas: Option<&app::CanvasDocument>) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let Some(canvas) = canvas else {
        return names;
    };
    for node in canvas.nodes() {
        let app::CanvasNodeData::Media(media) = node.data() else {
            continue;
        };
        if media.is_empty() {
            continue;
        }
        let Some(label) = media
            .label()
            .map(str::trim)
            .filter(|label| !label.is_empty())
        else {
            continue;
        };
        names
            .entry(normalize_media_path(media.src()).to_owned())
            .or_insert_with(|| label.to_owned());
    }
    names
}

fn normalize_media_path(path: &str) -> &str {
    path.strip_prefix("media/").unwrap_or(path)
}

fn selector_label_from_value(selector: SelectorValue) -> SelectorLabel {
    match selector {
        SelectorValue::Name => SelectorLabel::Name,
        SelectorValue::Summary => SelectorLabel::Summary,
        SelectorValue::Desc => SelectorLabel::Description,
        SelectorValue::Anchor => SelectorLabel::Anchor,
        SelectorValue::Image => SelectorLabel::Image,
        SelectorValue::Output => SelectorLabel::Output,
        SelectorValue::First => SelectorLabel::FirstFrame,
        SelectorValue::Last => SelectorLabel::LastFrame,
        SelectorValue::Time(time) => SelectorLabel::Time {
            milliseconds: time.get(),
        },
        SelectorValue::Frame(frame) => SelectorLabel::Frame { index: frame.get() },
        SelectorValue::Ratio(ratio) => SelectorLabel::Ratio {
            basis_points: ratio.get(),
        },
        _ => SelectorLabel::Name,
    }
}

fn reference_display(
    category: SymbolCategory,
    base_name: &str,
    selector_label: Option<SelectorLabel>,
    open_hint: Option<String>,
) -> ReferenceDisplay {
    let mut name = base_name.to_owned();
    if let Some(selector) = selector_label {
        let label = selector_label_text(selector);
        if !label.is_empty() {
            name = format!("{name} · {label}");
        }
    }
    let mut display = ReferenceDisplay::new(name)
        .category(reference_category(category))
        .accessibility_label(accessibility_label(category, base_name))
        .interactive(true);
    if let Some(hint) = open_hint {
        display = display.open_hint(hint);
    }
    display
}

fn resolved_display(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Option<ReferenceDisplay> {
    resolved_display_with_canvas(snapshot, &SymbolScope::Global, source, &HashMap::new())
}

fn resolved_display_with_canvas(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
    canvas_media_names: &HashMap<String, String>,
) -> Option<ReferenceDisplay> {
    let address = reference_source_address(source)?;
    let target = Target::parse(address).ok()?;
    let canvas_name = target
        .media_path()
        .and_then(|path| canvas_media_names.get(normalize_media_path(path)))
        .map(String::as_str);
    let Ok(resolved) = resolve_in_scope(snapshot, scope, &target) else {
        let name = canvas_name?;
        let selector = target.selector().map(selector_label_from_value);
        return Some(reference_display(
            SymbolCategory::Media,
            name,
            selector,
            None,
        ));
    };
    let open_hint = match resolved.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => {
            let name = if resolved.category() == SymbolCategory::Variant {
                resolved
                    .source_symbol()
                    .and_then(|root| snapshot.resolve_row_in_scope(scope, root.as_str()))
                    .map(|row| row.display_name().to_owned())
                    .unwrap_or_else(|| resolved.display_name().to_owned())
            } else {
                resolved.display_path().to_owned()
            };
            let modifier = if cfg!(target_os = "macos") {
                "⌘"
            } else {
                "Ctrl"
            };
            Some(t!("doc.reference.open_chip", name = name, modifier = modifier).into_owned())
        }
        SymbolCategory::Project
        | SymbolCategory::Media
        | SymbolCategory::GenerationNode
        | SymbolCategory::Document
        | SymbolCategory::Section
        | SymbolCategory::TimeMarker => None,
        _ => None,
    };
    let base_name = canvas_name.unwrap_or_else(|| resolved.display_path());
    Some(reference_display(
        resolved.category(),
        base_name,
        resolved.selector_label(),
        open_hint,
    ))
}

pub fn reference_display_name(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Option<String> {
    let address = reference_source_address(source)?;
    Some(
        resolved_display(snapshot, source)
            .map(|display| display.name)
            .unwrap_or_else(|| address.to_owned()),
    )
}

pub fn resolved_reference_name(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Option<String> {
    reference_source_address(source)?;
    resolved_display(snapshot, source).map(|display| display.name)
}

pub fn resolved_reference_name_in_scope(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
) -> Option<String> {
    reference_source_address(source)?;
    resolved_display_with_canvas(snapshot, scope, source, &HashMap::new())
        .map(|display| display.name)
}

fn accessibility_label(category: SymbolCategory, name: &str) -> String {
    format!("{} {name}", category_name(category))
}

fn invalid_reference_label(address: &str) -> String {
    t!("doc.reference.invalid", address = address).into_owned()
}

pub(crate) fn selector_label_text(label: SelectorLabel) -> String {
    match label {
        SelectorLabel::Name => t!("doc.reference.selector.name").into_owned(),
        SelectorLabel::Summary => t!("doc.reference.selector.summary").into_owned(),
        SelectorLabel::Description => t!("doc.reference.selector.desc").into_owned(),
        SelectorLabel::Anchor => t!("design.reference.selector.anchor").into_owned(),
        SelectorLabel::Image => t!("doc.reference.selector.image").into_owned(),
        SelectorLabel::Output => t!("doc.reference.selector.output").into_owned(),
        SelectorLabel::FirstFrame => t!("doc.reference.selector.first").into_owned(),
        SelectorLabel::LastFrame => t!("doc.reference.selector.last").into_owned(),
        SelectorLabel::Time { milliseconds } => t!(
            "doc.reference.selector.time",
            value = selector_seconds(milliseconds)
        )
        .into_owned(),
        SelectorLabel::Frame { index } => {
            t!("doc.reference.selector.frame", index = index + 1).into_owned()
        }
        SelectorLabel::Ratio { basis_points } => t!(
            "doc.reference.selector.ratio",
            value = selector_ratio(basis_points)
        )
        .into_owned(),
        _ => String::new(),
    }
}

fn selector_seconds(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    let remainder = milliseconds % 1000;
    let decimal = if remainder == 0 {
        String::new()
    } else {
        let digits = format!("{remainder:03}");
        format!(".{}", digits.trim_end_matches('0'))
    };
    if seconds < 60 {
        return format!("{seconds}{decimal}s");
    }
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    format!("{minutes}:{seconds:02}{decimal}")
}

fn selector_ratio(basis_points: u64) -> String {
    let whole = basis_points / 100;
    let remainder = basis_points % 100;
    if remainder == 0 {
        return format!("{whole}%");
    }
    let digits = format!("{remainder:02}");
    format!("{whole}.{}%", digits.trim_end_matches('0'))
}

pub fn reference_category(category: SymbolCategory) -> ReferenceCategory {
    match category {
        SymbolCategory::Project => ReferenceCategory::Unknown,
        SymbolCategory::Entity => ReferenceCategory::Entity,
        SymbolCategory::Variant => ReferenceCategory::Variant,
        SymbolCategory::Media => ReferenceCategory::Media,
        SymbolCategory::GenerationNode => ReferenceCategory::Generation,
        SymbolCategory::Document => ReferenceCategory::Document,
        SymbolCategory::Section => ReferenceCategory::Section,
        SymbolCategory::TimeMarker => ReferenceCategory::Selector,
        _ => ReferenceCategory::Unknown,
    }
}

pub fn canvas_image_candidates(
    canvas: Option<&app::CanvasDocument>,
    query: &str,
) -> Vec<MentionCandidate> {
    let Some(canvas) = canvas else {
        return Vec::new();
    };
    let search = SearchQuery::new(query);
    let mut matcher = SearchMatcher::new();
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    for node in canvas.nodes() {
        let app::CanvasNodeData::Media(media) = node.data() else {
            continue;
        };
        if media.is_empty() || media.inferred_kind() != app::MediaNodeKind::Image {
            continue;
        }
        let source = media.src();
        if !seen.insert(source.to_owned()) {
            continue;
        }
        let file_name = source.rsplit('/').next().unwrap_or(source);
        let label = media
            .label()
            .map(str::to_owned)
            .unwrap_or_else(|| file_name.to_owned());
        if search.is_empty() {
            candidates.push((
                0,
                SearchForms::default(),
                MentionCandidate::canvas_image(label, source),
            ));
            continue;
        }
        let aliases = if file_name == label.as_str() {
            Vec::new()
        } else {
            vec![file_name.to_owned()]
        };
        let forms = SearchForms::for_candidate(&label, &aliases, "", None);
        if let Some(result) = matcher.match_forms(&forms, &search) {
            let candidate = MentionCandidate::canvas_image(label, source).with_match(
                result.label_ranges().to_vec(),
                result.pinyin_only(),
            );
            candidates.push((result.score(), forms, candidate));
        }
    }
    if !search.is_empty() {
        candidates.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.pinyin().cmp(right.1.pinyin()))
                .then_with(|| left.1.normalized_name().cmp(right.1.normalized_name()))
        });
    }
    candidates
        .into_iter()
        .map(|(_, _, candidate)| candidate)
        .collect()
}

pub fn category_name(category: SymbolCategory) -> String {
    match category {
        SymbolCategory::Project => t!("doc.reference.category.unknown").into_owned(),
        SymbolCategory::Entity => t!("doc.reference.category.entity").into_owned(),
        SymbolCategory::Variant => t!("doc.reference.category.variant").into_owned(),
        SymbolCategory::Media => t!("doc.reference.category.media").into_owned(),
        SymbolCategory::GenerationNode => t!("doc.reference.category.generation").into_owned(),
        SymbolCategory::Document => t!("doc.reference.category.document").into_owned(),
        SymbolCategory::Section => t!("doc.reference.category.section").into_owned(),
        SymbolCategory::TimeMarker => t!("doc.reference.category.time_marker").into_owned(),
        _ => t!("doc.reference.category.unknown").into_owned(),
    }
}

fn category_concept(category: SymbolCategory) -> Concept {
    match category {
        SymbolCategory::Project => Concept::Projects,
        SymbolCategory::Entity => Concept::Entity,
        SymbolCategory::Variant => Concept::Group,
        SymbolCategory::Media => Concept::Image,
        SymbolCategory::GenerationNode => Concept::Generate,
        SymbolCategory::Document => Concept::Document,
        SymbolCategory::Section => Concept::Document,
        SymbolCategory::TimeMarker => Concept::Video,
        _ => Concept::Group,
    }
}

fn candidate_concept(kind: &MentionCandidateKind) -> Concept {
    match kind {
        MentionCandidateKind::Symbol(category) => category_concept(*category),
        MentionCandidateKind::Category { scope } => match *scope {
            "template" => Concept::Document,
            "canvas" => Concept::Canvas,
            "asset" => Concept::AssetLibrary,
            _ => Concept::Folder,
        },
        MentionCandidateKind::Template { .. } => Concept::Document,
        MentionCandidateKind::Skill { .. } | MentionCandidateKind::PluginCommand { .. } => {
            Concept::Plugins
        }
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            Concept::Canvas
        }
        MentionCandidateKind::CanvasImage { .. } => Concept::Image,
        MentionCandidateKind::AssetFile { .. } => Concept::AssetLibrary,
        MentionCandidateKind::AssetDirectory { .. } => Concept::Folder,
    }
}

fn candidate_kind_label(kind: &MentionCandidateKind) -> String {
    match kind {
        MentionCandidateKind::Symbol(category) => category_name(*category),
        MentionCandidateKind::Category { .. } => t!("agent.mention.group.scopes").into_owned(),
        MentionCandidateKind::Template { .. } => t!("agent.mention.group.templates").into_owned(),
        MentionCandidateKind::Skill { .. } => t!("agent.mention.scope.skills").into_owned(),
        MentionCandidateKind::PluginCommand { .. } => {
            t!("agent.mention.group.plugin_commands").into_owned()
        }
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            t!("agent.mention.group.canvas").into_owned()
        }
        MentionCandidateKind::CanvasImage { .. } => {
            t!("doc.mention.group.this_canvas").into_owned()
        }
        MentionCandidateKind::AssetFile { .. } | MentionCandidateKind::AssetDirectory { .. } => {
            t!("agent.mention.group.assets").into_owned()
        }
    }
}

fn candidate_category_label(candidate: &MentionCandidate) -> String {
    if candidate.is_selector() {
        t!("doc.reference.category.selector").into_owned()
    } else {
        candidate_kind_label(candidate.kind())
    }
}

fn candidate_group_label(kind: &MentionCandidateKind) -> String {
    match kind {
        MentionCandidateKind::Symbol(_) => t!("agent.mention.group.symbols").into_owned(),
        MentionCandidateKind::Category { .. } => t!("agent.mention.group.scopes").into_owned(),
        MentionCandidateKind::Template { .. } => t!("agent.mention.group.templates").into_owned(),
        MentionCandidateKind::Skill { .. } => t!("agent.mention.scope.skills").into_owned(),
        MentionCandidateKind::PluginCommand { .. } => {
            t!("agent.mention.group.plugin_commands").into_owned()
        }
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            t!("agent.mention.group.canvas").into_owned()
        }
        MentionCandidateKind::CanvasImage { .. } => {
            t!("doc.mention.group.this_canvas").into_owned()
        }
        MentionCandidateKind::AssetFile { .. } | MentionCandidateKind::AssetDirectory { .. } => {
            t!("agent.mention.group.assets").into_owned()
        }
    }
}

fn candidate_badge(kind: &MentionCandidateKind) -> Option<String> {
    match kind {
        MentionCandidateKind::Template {
            kind: template_kind,
            scope,
            ..
        } => {
            let kind = match template_kind {
                app::TemplateKind::Drafting => t!("file_tree.template.kind.drafting").into_owned(),
                app::TemplateKind::Fragment => t!("file_tree.template.kind.fragment").into_owned(),
            };
            let scope = match scope {
                app::TemplateScope::Builtin => t!("file_tree.template.scope.builtin").into_owned(),
                app::TemplateScope::Global => t!("file_tree.template.scope.global").into_owned(),
                app::TemplateScope::Project => t!("file_tree.template.scope.project").into_owned(),
            };
            Some(format!("{kind} · {scope}"))
        }
        MentionCandidateKind::Skill { builtin, .. } => {
            if *builtin {
                Some(t!("agent.tool.read_skill.builtin").into_owned())
            } else {
                None
            }
        }
        MentionCandidateKind::PluginCommand { plugin_name, .. } => Some(plugin_name.clone()),
        MentionCandidateKind::CanvasImage { .. } => {
            Some(t!("doc.mention.group.this_canvas").into_owned())
        }
        MentionCandidateKind::Category { .. }
        | MentionCandidateKind::CanvasFile { .. }
        | MentionCandidateKind::AssetDirectory { .. } => Some("→".to_owned()),
        MentionCandidateKind::Symbol(_)
        | MentionCandidateKind::CanvasOutput { .. }
        | MentionCandidateKind::AssetFile { .. } => None,
    }
}

type RowPick = dyn Fn(usize, &mut Window, &mut App);
type BackAction = dyn Fn(&mut Window, &mut App);

enum PickerRow {
    Group(String),
    Candidate(usize),
    MoreResults,
}

fn char_ranges_to_byte_ranges(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut boundaries = text
        .char_indices()
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    boundaries.push(text.len());
    let char_count = boundaries.len().saturating_sub(1);
    let mut converted = ranges
        .iter()
        .filter_map(|range| {
            let start = *boundaries.get(range.start.min(char_count))?;
            let end = *boundaries.get(range.end.min(char_count))?;
            (start < end).then_some(start..end)
        })
        .collect::<Vec<_>>();
    converted.sort_by_key(|range| range.start);
    converted.dedup();
    converted
}

fn candidate_label(
    label: &str,
    match_ranges: &[Range<usize>],
    theme: &AppTheme,
    size: Size,
    cx: &App,
) -> AnyElement {
    let metrics = theme.style.typography(TypographyRole::Control, size);
    let text_style = TextStyle {
        color: theme.colors.text.secondary,
        font_family: metrics.family.into(),
        font_size: super::scaled(metrics.size, cx).into(),
        line_height: super::scaled(metrics.line_height, cx).into(),
        font_weight: metrics.weight,
        ..Default::default()
    };
    let highlight_style = HighlightStyle {
        color: Some(theme.colors.text.primary),
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
    };
    let highlights = char_ranges_to_byte_ranges(label, match_ranges)
        .into_iter()
        .map(|range| (range, highlight_style));
    StyledText::new(SharedString::from(label.to_owned()))
        .with_default_highlights(&text_style, highlights)
        .into_any_element()
}

fn picker_group_row(label: String, row_height: Pixels, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    div()
        .flex_none()
        .w_full()
        .min_w_0()
        .h(row_height)
        .flex()
        .items_center()
        .px(theme.style.space.control_padding_x)
        .child(
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(SharedString::from(label)),
        )
        .into_any_element()
}

fn picker_more_row(picker_id: &ElementId, row_height: Pixels, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    div()
        .id(ElementId::Name(format!("{picker_id}-more-results").into()))
        .test_support()
        .flex_none()
        .w_full()
        .min_w_0()
        .h(row_height)
        .flex()
        .items_center()
        .px(theme.style.space.control_padding_x)
        .child(
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(SharedString::from(
                t!("doc.mention.more_results").into_owned(),
            )),
        )
        .into_any_element()
}

fn picker_candidate_row(
    picker_id: &ElementId,
    index: usize,
    candidate: &MentionCandidate,
    selected: bool,
    on_pick: &Option<Rc<RowPick>>,
    on_drill: &Option<Rc<RowPick>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let row_height = theme.style.size_metrics(size).list_row_height;
    let muted = theme.colors.text.muted;
    let badge = candidate_badge(candidate.kind());
    let metadata = candidate
        .parent_label()
        .map(str::to_owned)
        .unwrap_or_else(|| match candidate.kind() {
            MentionCandidateKind::Skill { name, .. } => format!("/skill:{name}"),
            MentionCandidateKind::PluginCommand { command, .. } => command.clone(),
            _ => candidate.address().to_owned(),
        });
    let drill = if candidate.child_count() > 0 {
        on_drill.as_ref().map(|handler| {
            let handler = handler.clone();
            let drill_id =
                ElementId::Name(format!("{picker_id}-{}-drill", candidate.address()).into());
            let drill_tooltip = t!("doc.mention.drill_tooltip").into_owned();
            action_button_sized(drill_id, true, Size::Small, cx)
                .ghost()
                .icon(Icon::new(concept(Concept::Expand)))
                .label(SharedString::from(candidate.child_count().to_string()))
                .tooltip(drill_tooltip.clone())
                .accessibility_label(format!(
                    "{} {}",
                    candidate.accessibility_label(),
                    drill_tooltip
                ))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    (handler.as_ref())(index, window, cx);
                })
                .into_any_element()
        })
    } else {
        None
    };
    let pinyin_tag = candidate.pinyin_only().then(|| {
        Tag::new()
            .outline()
            .with_size(Size::XSmall)
            .child(SharedString::from(t!("doc.mention.pinyin").into_owned()))
            .into_any_element()
    });
    let badge_tag = badge.map(|text| {
        Tag::new()
            .outline()
            .with_size(Size::XSmall)
            .child(SharedString::from(text))
            .into_any_element()
    });
    let trailing = if pinyin_tag.is_some() || badge_tag.is_some() || drill.is_some() {
        Some(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .when_some(pinyin_tag, |row, tag| row.child(tag))
                .when_some(badge_tag, |row, tag| row.child(tag))
                .when_some(drill, |row, drill| row.child(drill))
                .into_any_element(),
        )
    } else {
        None
    };
    let row = Row::new(ElementId::Name(
        format!("{picker_id}-{}", candidate.address()).into(),
    ))
    .leading(
        Icon::new(concept(candidate_concept(candidate.kind())))
            .with_size(Size::Small)
            .text_color(if selected {
                theme.colors.accent.text
            } else {
                muted
            }),
    )
    .selected(selected)
    .region_focused(true)
    .instant_selection()
    .label(candidate.accessibility_label())
    .hide_label()
    .child(div().flex_1().min_w_0().truncate().child(candidate_label(
        candidate.label(),
        candidate.match_ranges(),
        theme,
        size,
        cx,
    )))
    .child(
        typography(
            div().min_w_0().max_w_1_2().truncate(),
            TypographyRole::Metadata,
            size,
            cx,
        )
        .text_color(muted)
        .child(SharedString::from(metadata)),
    )
    .when_some(trailing, |row, trailing| row.trailing(trailing));
    let on_pick = on_pick.as_ref().map(Rc::clone);
    div()
        .flex_none()
        .w_full()
        .min_w_0()
        .h(row_height)
        .child(match on_pick {
            Some(handler) => row
                .on_click(move |_, window, cx| (handler.as_ref())(index, window, cx))
                .into_any_element(),
            None => row.into_any_element(),
        })
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MentionHintAction {
    Preview,
    Expand,
    Selector,
    Insert,
    Close,
    Back,
}

impl MentionHintAction {
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Preview => &["↑↓"],
            Self::Expand => &["/", "→"],
            Self::Selector => &["#"],
            Self::Insert => &["Enter"],
            Self::Close => &["Esc"],
            Self::Back => &["←"],
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Preview => "doc.mention.hint.preview",
            Self::Expand => "doc.mention.hint.expand",
            Self::Selector => "doc.mention.hint.selector",
            Self::Insert => "doc.mention.hint.insert",
            Self::Close => "doc.mention.hint.close",
            Self::Back => "doc.mention.hint.back",
        }
    }
}

fn mention_hint_actions(candidate: Option<&MentionCandidate>) -> Vec<MentionHintAction> {
    let Some(candidate) = candidate else {
        return vec![
            MentionHintAction::Preview,
            MentionHintAction::Insert,
            MentionHintAction::Close,
        ];
    };
    if candidate.is_selector() {
        return vec![
            MentionHintAction::Preview,
            MentionHintAction::Insert,
            MentionHintAction::Back,
            MentionHintAction::Close,
        ];
    }
    let mut actions = vec![MentionHintAction::Preview];
    if candidate.child_count() > 0 && candidate.has_selectors() {
        actions.push(MentionHintAction::Expand);
    }
    if candidate.has_selectors() {
        actions.push(MentionHintAction::Selector);
    }
    actions.push(MentionHintAction::Insert);
    actions.push(MentionHintAction::Close);
    actions
}

#[derive(IntoElement)]
pub struct MentionPicker {
    id: ElementId,
    state: MentionState,
    on_pick: Option<Rc<RowPick>>,
    on_drill: Option<Rc<RowPick>>,
    on_back: Option<Rc<BackAction>>,
}

impl MentionPicker {
    pub fn new(id: impl Into<ElementId>, state: &MentionState) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            on_pick: None,
            on_drill: None,
            on_back: None,
        }
    }

    pub fn on_pick(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    pub fn on_drill(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_drill = Some(Rc::new(handler));
        self
    }

    pub fn on_back(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_back = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MentionPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let list_id = ElementId::Name(format!("{}-rows", self.id).into());
        let scroll_state = window.use_keyed_state(list_id.clone(), cx, |_, _| {
            (
                UniformListScrollHandle::new(),
                std::cell::Cell::new(None::<usize>),
            )
        });
        let (scroll, previous) = scroll_state.read(cx);
        let scroll = scroll.clone();
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let secondary = theme.colors.text.secondary;
        let row_height = theme.style.size_metrics(size).list_row_height;
        let max_list_height = window.viewport_size().height * 0.4;
        let header_id = ElementId::Name(format!("{}-header", self.id).into());
        let title_id = ElementId::Name(format!("{}-title", self.id).into());
        let count_id = ElementId::Name(format!("{}-count", self.id).into());
        let hint_id = ElementId::Name(format!("{}-hint", self.id).into());
        let preview_id = ElementId::Name(format!("{}-preview", self.id).into());
        let preview_name_id = ElementId::Name(format!("{}-preview-name", self.id).into());
        let preview_address_id = ElementId::Name(format!("{}-preview-address", self.id).into());
        let preview_text_id = ElementId::Name(format!("{}-preview-text", self.id).into());
        let selected = self.state.selected_index();
        let preview = self.state.selected().map(|candidate| {
            (
                SharedString::from(candidate.label().to_owned()),
                SharedString::from(candidate.address().to_owned()),
                SharedString::from(candidate_category_label(candidate)),
                (!candidate.preview().is_empty())
                    .then(|| SharedString::from(candidate.preview().to_owned())),
            )
        });
        let result_count = crate::i18n::localize_count(
            "doc.search.result_count",
            self.state.candidates().len(),
        );
        let back_handler = self
            .on_back
            .clone()
            .filter(|_| self.state.step_back().is_some());
        let back_button = back_handler.as_ref().map(|handler| {
            let handler = Rc::clone(handler);
            let id = ElementId::Name(format!("{}-back", self.id).into());
            IconButton::new(
                id,
                Icon::new(concept(Concept::Back)),
                t!("doc.mention.back").into_owned(),
            )
            .with_size(Size::Small)
            .on_click(move |_, window, cx| (handler.as_ref())(window, cx))
        });
        let hint_actions = mention_hint_actions(self.state.selected());
        let candidates = self.state.candidates();
        let distinct_groups = candidates
            .iter()
            .map(|candidate| candidate_group_label(candidate.kind()))
            .collect::<HashSet<_>>();
        let show_groups = distinct_groups.len() > 1;
        let mut flat_rows = Vec::with_capacity(candidates.len() + distinct_groups.len() + 1);
        let mut last_group: Option<String> = None;
        let mut selected_row = None;
        for (index, candidate) in candidates.iter().enumerate() {
            if show_groups {
                let group = candidate_group_label(candidate.kind());
                if last_group.as_deref() != Some(group.as_str()) {
                    flat_rows.push(PickerRow::Group(group.clone()));
                    last_group = Some(group);
                }
            }
            if index == selected {
                selected_row = Some(flat_rows.len());
            }
            flat_rows.push(PickerRow::Candidate(index));
        }
        if candidates.len() >= MENTION_LIMIT {
            flat_rows.push(PickerRow::MoreResults);
        }
        if let Some(row) = selected_row
            && previous.replace(Some(row)) != Some(row)
        {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        let row_count = flat_rows.len();
        let list_height = (row_height * row_count as f32).min(max_list_height);
        let state_for_rows = self.state.clone();
        let rows_for_render = Rc::new(flat_rows);
        let picker_id = self.id.clone();
        let on_pick = self.on_pick.clone();
        let on_drill = self.on_drill.clone();
        let list_rows_id = ElementId::Name(format!("{}-rows-list", self.id).into());
        let base_scroll = scroll.0.borrow().base_handle.clone();
        v_flex()
            .id(self.id.clone())
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .p(theme.style.space.panel_padding)
            .rounded(theme.style.radius.md)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .bg(theme.colors.surface.raised)
            .shadow(theme.floating_shadow(Elevation::Popover))
            .overflow_hidden()
            .cursor_default()
            .role(Role::List)
            .aria_label(t!("doc.mention.title").into_owned())
            .child(
                h_flex()
                    .id(header_id)
                    .flex_none()
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .when_some(back_button, |header, button| header.child(button))
                    .child(
                        typography(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .id(title_id)
                                .test_support()
                                .when_some(back_handler, |title, handler| {
                                    title
                                        .role(Role::Button)
                                        .aria_label(t!("doc.mention.back").into_owned())
                                        .cursor_default()
                                        .on_click(move |_, window, cx| {
                                            (handler.as_ref())(window, cx)
                                        })
                                }),
                            TypographyRole::FieldLabel,
                            size,
                            cx,
                        )
                        .text_color(secondary)
                        .child(
                            self.state.breadcrumb().cloned().unwrap_or_else(|| {
                                SharedString::from(t!("doc.mention.title").into_owned())
                            }),
                        ),
                    )
                    .child(
                        typography(
                            div()
                                .flex_shrink_0()
                                .id(count_id)
                                .test_support(),
                            TypographyRole::Metadata,
                            size,
                            cx,
                        )
                        .text_color(muted)
                        .child(SharedString::from(result_count)),
                    ),
            )
            .child(
                v_flex()
                    .id(list_id)
                    .test_support()
                    .w_full()
                    .min_h_0()
                    .min_w_0()
                    .max_h(max_list_height)
                    .overflow_hidden()
                    .child(
                        uniform_list(list_rows_id, row_count, move |range, _window, cx| {
                            range
                                .filter_map(|row_index| match rows_for_render.get(row_index)? {
                                    PickerRow::Group(label) => {
                                        Some(picker_group_row(label.clone(), row_height, cx))
                                    }
                                    PickerRow::Candidate(candidate_index) => {
                                        let candidate =
                                            state_for_rows.candidates().get(*candidate_index)?;
                                        Some(picker_candidate_row(
                                            &picker_id,
                                            *candidate_index,
                                            candidate,
                                            *candidate_index == selected,
                                            &on_pick,
                                            &on_drill,
                                            cx,
                                        ))
                                    }
                                    PickerRow::MoreResults => {
                                        Some(picker_more_row(&picker_id, row_height, cx))
                                    }
                                })
                                .collect::<Vec<AnyElement>>()
                        })
                        .track_scroll(&scroll)
                        .w_full()
                        .min_w_0()
                        .h(list_height)
                        .on_scroll(move |event, window, cx| {
                            contain_vertical_scroll(&base_scroll, event, window, cx)
                        }),
                    ),
            )
            .when_some(preview, |popup, (name, address, category, detail)| {
                popup.child(
                    v_flex()
                        .id(preview_id)
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.field_detail_gap)
                        .pt(theme.style.space.control_gap)
                        .border_t(theme.style.border.divider_width)
                        .border_color(theme.border_hairline())
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    typography(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .id(preview_name_id)
                                            .test_support(),
                                        TypographyRole::Control,
                                        size,
                                        cx,
                                    )
                                    .child(name),
                                )
                                .child(
                                    Tag::new()
                                        .outline()
                                        .with_size(Size::XSmall)
                                        .flex_shrink_0()
                                        .child(category),
                                ),
                        )
                        .child(
                            typography(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .id(preview_address_id)
                                    .test_support(),
                                TypographyRole::Metadata,
                                size,
                                cx,
                            )
                            .text_color(muted)
                            .child(address),
                        )
                        .when_some(detail, |column, detail| {
                            column.child(
                                typography(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .id(preview_text_id)
                                        .test_support(),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .text_color(secondary)
                                .child(detail),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .pt(theme.style.space.control_gap)
                    .border_t(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
                    .child(
                        h_flex()
                            .id(hint_id)
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .children(
                                hint_actions.into_iter().map(|action| {
                                    h_flex()
                                        .items_center()
                                        .gap(theme.style.space.field_label_gap)
                                        .children(action.keys().iter().map(|key| {
                                            shortcut_keycap(Kbd::label(*key), cx).into_any_element()
                                        }))
                                        .child(
                                            typography(
                                                div(),
                                                TypographyRole::Caption,
                                                size,
                                                cx,
                                            )
                                            .text_color(muted)
                                            .child(SharedString::from(
                                                t!(action.label_key()).into_owned(),
                                            )),
                                        )
                                        .into_any_element()
                                }),
                            ),
                    ),
            )
    }
}

#[derive(IntoElement)]
pub struct ReferenceChip {
    id: ElementId,
    label: SharedString,
    accessibility_label: SharedString,
    preview: Option<SharedString>,
    category: ReferenceCategory,
    invalid: bool,
    warning: bool,
    inline: bool,
    on_click: Option<Rc<ChipClick>>,
}

type ChipClick = dyn Fn(&ClickEvent, &mut Window, &mut App);

impl ReferenceChip {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        accessibility_label: impl Into<SharedString>,
        category: ReferenceCategory,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessibility_label: accessibility_label.into(),
            preview: None,
            category,
            invalid: false,
            warning: false,
            inline: false,
            on_click: None,
        }
    }

    pub fn preview(mut self, preview: impl Into<SharedString>) -> Self {
        self.preview = Some(preview.into());
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn warning(mut self, warning: bool) -> Self {
        self.warning = warning;
        self
    }

    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    fn effective_accessibility_label(&self) -> SharedString {
        if !self.accessibility_label.is_empty() {
            self.accessibility_label.clone()
        } else if self.invalid {
            SharedString::from(invalid_reference_label(&self.label))
        } else if self.warning {
            self.label.clone()
        } else {
            self.accessibility_label.clone()
        }
    }

    fn effective_preview(&self) -> Option<SharedString> {
        let preview = self.preview.clone().or_else(|| {
            self.invalid
                .then(|| SharedString::from(invalid_reference_label(&self.label)))
        })?;
        if self.label.is_empty() || preview.contains(self.label.as_ref()) {
            Some(preview)
        } else {
            Some(SharedString::from(format!("{} · {}", self.label, preview)))
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ReferenceChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let icon = if self.invalid {
            super::icons::status(StatusTone::Danger)
        } else if self.warning {
            super::icons::status(StatusTone::Warning)
        } else {
            concept(reference_concept(self.category))
        };
        let icon_color = if self.invalid {
            Some(theme.colors.status.danger)
        } else if self.warning {
            Some(theme.colors.status.warning)
        } else {
            None
        };
        let label_color = if self.invalid {
            theme.colors.status.danger
        } else if self.warning {
            theme.colors.status.warning
        } else {
            theme.colors.text.secondary
        };
        let accessibility_label = self.effective_accessibility_label();
        let preview = self.effective_preview();
        let body_metrics = theme.style.typography(TypographyRole::Body, size);
        let caption_metrics = theme.style.typography(TypographyRole::Caption, size);
        let chip_gap = if self.inline {
            theme.style.space.field_detail_gap
        } else {
            theme.style.space.control_gap
        };
        let icon_size = if self.inline {
            Size::Size(super::scaled(body_metrics.size, cx))
        } else {
            Size::XSmall
        };
        let label = if self.inline {
            typography(
                div()
                    .min_w(theme.style.space.control_height)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle(),
                TypographyRole::Body,
                size,
                cx,
            )
            .line_height(super::scaled(caption_metrics.line_height, cx))
            .text_color(label_color)
            .child(self.label)
        } else {
            typography(
                div()
                    .min_w(theme.style.space.control_height)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(label_color)
            .child(self.label)
        };
        let chip = Tag::new()
            .outline()
            .with_size(Size::Small)
            .min_w_0()
            .max_w_full()
            .when(self.inline, |tag| {
                tag.py(Pixels::ZERO)
                    .px(theme.style.space.field_detail_gap)
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(chip_gap)
                    .min_w_0()
                    .child(
                        Icon::new(icon)
                            .with_size(icon_size)
                            .flex_shrink_0()
                            .when_some(icon_color, |icon, color| icon.text_color(color)),
                    )
                    .child(label),
            );
        let interactive = self.on_click.clone();
        let clickable = interactive.is_some();
        div()
            .id(self.id)
            .test_support()
            .flex_shrink_0()
            .max_w_full()
            .role(if clickable { Role::Button } else { Role::Label })
            .aria_label(accessibility_label)
            .when(clickable, |element| element.tab_index(0))
            .when(clickable, |element| {
                element.focus_visible(|style| {
                    style.shadow(
                        theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel),
                    )
                })
            })
            .when_some(preview, |element, preview| {
                element.tooltip(move |window, cx| Tooltip::new(preview.clone()).build(window, cx))
            })
            .when_some(interactive.clone(), |element, handler| {
                element.on_click(move |event, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        return;
                    }
                    (handler.as_ref())(event, window, cx);
                })
            })
            .when_some(interactive, |element, handler| {
                element.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.is_held
                        || event.keystroke.modifiers.modified()
                        || !matches!(event.keystroke.key.as_str(), "enter" | "space")
                    {
                        return;
                    }
                    (handler.as_ref())(&ClickEvent::default(), window, cx);
                    cx.stop_propagation();
                })
            })
            .child(chip)
    }
}

fn reference_concept(category: ReferenceCategory) -> Concept {
    match category {
        ReferenceCategory::Entity | ReferenceCategory::Variant => Concept::Assistant,
        ReferenceCategory::Media => Concept::Image,
        ReferenceCategory::Generation => Concept::Generate,
        ReferenceCategory::Document | ReferenceCategory::Section => Concept::Document,
        ReferenceCategory::Selector | ReferenceCategory::Unknown => Concept::Group,
        _ => Concept::Group,
    }
}

pub fn diagnostic_key(code: &str) -> String {
    if code.starts_with("providers.") {
        return format!("semantic_diagnostics.{code}");
    }
    let bare = code.strip_prefix("project_model.").unwrap_or(code);
    format!("semantic_diagnostics.project_model.{bare}")
}

pub(crate) fn localized_list_separator() -> &'static str {
    if rust_i18n::locale().starts_with("zh") {
        "、"
    } else {
        ", "
    }
}

pub fn format_diagnostic(diagnostic: &app::Diagnostic) -> String {
    if let Some(error) = diagnostic.error() {
        let mut params = Map::new();
        if let Some(field) = diagnostic.field() {
            params.insert("field".to_owned(), Value::String(field.to_owned()));
        }
        if let Some(label) = diagnostic.label() {
            params.insert("label".to_owned(), Value::String(label.to_owned()));
        }
        if let Some(value) = diagnostic.value() {
            params.insert("value".to_owned(), Value::String(value.to_owned()));
        }
        if let Some(expected) = diagnostic.expected() {
            params.insert("expected".to_owned(), Value::String(expected.to_owned()));
        }
        let message = crate::i18n::localize_error_message(
            error.code(),
            error.detail_key(),
            error.domain_code(),
            &params,
        );
        return match error.external_message() {
            Some(quote) => format!("{message} · “{quote}”"),
            None => message,
        };
    }
    let expected = if diagnostic.allowed_values().is_empty() {
        diagnostic.expected().map(str::to_owned)
    } else {
        Some(diagnostic.allowed_values().join(localized_list_separator()))
    };
    format_diagnostic_parts(
        diagnostic.code().as_str(),
        diagnostic.field(),
        diagnostic.label(),
        diagnostic.value(),
        expected.as_deref(),
    )
}

pub fn format_diagnostic_error(error: &app::AppError) -> String {
    let field = error_param(error, "field").or_else(|| error_param(error, "parameter"));
    let label = error_param(error, "label");
    let value = error_param(error, "value");
    let expected = error_param(error, "allowed_values")
        .map(|values| {
            values
                .split(", ")
                .collect::<Vec<_>>()
                .join(localized_list_separator())
        })
        .or_else(|| error_param(error, "expected"));
    format_diagnostic_parts(
        error.code().as_str(),
        field.as_deref(),
        label.as_deref(),
        value.as_deref(),
        expected.as_deref(),
    )
}

fn error_param(error: &app::AppError, key: &str) -> Option<String> {
    match error.params().get(key)? {
        app::ParamValue::Text(text) => Some(text.clone()),
        app::ParamValue::Integer(value) => Some(value.to_string()),
        app::ParamValue::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

pub(crate) fn format_diagnostic_parts(
    code: &str,
    field: Option<&str>,
    label: Option<&str>,
    value: Option<&str>,
    expected: Option<&str>,
) -> String {
    let key = diagnostic_key(code);
    let explicit_label = label.filter(|value| !value.is_empty());
    let role_name =
        |value: &str| crate::i18n::input_role_label(value).unwrap_or_else(|| value.to_owned());
    let field = match explicit_label.or_else(|| field.filter(|value| !value.is_empty())) {
        Some(value) if explicit_label.is_some() => value.to_owned(),
        Some(value) if code.starts_with("providers.") => {
            crate::i18n::parameter_label(value).unwrap_or_else(|| role_name(value))
        }
        Some(value) => role_name(value),
        None => "%{field}".to_owned(),
    };
    let value = value
        .filter(|value| !value.is_empty())
        .unwrap_or("%{value}")
        .to_owned();
    let expected = expected
        .filter(|value| !value.is_empty())
        .map_or_else(|| "%{expected}".to_owned(), role_name);
    let message = t!(
        &key,
        field = field.as_str(),
        value = value.as_str(),
        expected = expected.as_str()
    )
    .into_owned();
    if message == key || message.contains("translation missing") {
        return t!("semantic_diagnostics.project_model.unknown", code = code).into_owned();
    }
    if !message.contains("%{") {
        return message;
    }
    let generic_key = format!("{key}_generic");
    let generic = t!(&generic_key).into_owned();
    if generic == generic_key || generic.contains("translation missing") || generic.contains("%{") {
        return t!("semantic_diagnostics.project_model.unknown", code = code).into_owned();
    }
    generic
}

pub fn diagnostic_message(code: &str) -> String {
    format_diagnostic_parts(code, None, None, None, None)
}

pub fn reference_addresses(source: &str) -> Vec<String> {
    let range = 0..source.len();
    project_model::scan_references(source, std::slice::from_ref(&range))
        .map(|reference| reference.text().to_owned())
        .collect()
}

pub fn reference_at_offset(source: &str, offset: usize) -> Option<String> {
    let range = 0..source.len();
    project_model::scan_references(source, std::slice::from_ref(&range))
        .find(|reference| {
            let span = reference.span();
            (span.start <= offset && offset < span.end)
                || (offset == span.end && span.start == span.end)
        })
        .map(|reference| reference.text().to_owned())
}

pub fn reference_source_address(source: &str) -> Option<&str> {
    source
        .strip_prefix("@{")
        .and_then(|rest| rest.strip_suffix('}'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceChipState {
    CurrentCanvas,
    OtherCanvas(SymbolId),
    Ambiguous(Vec<SymbolId>),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceChipResolution {
    label: String,
    accessibility_label: String,
    preview: Option<String>,
    category: ReferenceCategory,
    state: ReferenceChipState,
    locate_scope: SymbolScope,
}

impl ReferenceChipResolution {
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn accessibility_label(&self) -> &str {
        &self.accessibility_label
    }

    pub fn preview(&self) -> Option<&str> {
        self.preview.as_deref()
    }

    pub fn category(&self) -> ReferenceCategory {
        self.category
    }

    pub fn state(&self) -> &ReferenceChipState {
        &self.state
    }

    pub fn locate_scope(&self) -> &SymbolScope {
        &self.locate_scope
    }
}

pub fn reference_preview(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
) -> Option<String> {
    let resolution = resolve_reference_chip_internal(snapshot, scope, source, None);
    if let ReferenceChipState::Missing = &resolution.state {
        None
    } else {
        resolution.preview
    }
}

pub fn resolve_reference_chip(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
) -> ReferenceChipResolution {
    resolve_reference_chip_internal(snapshot, scope, source, None)
}

pub(crate) fn reference_canvas_candidates(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Vec<SymbolId> {
    let Some(address) = reference_source_address(source) else {
        return Vec::new();
    };
    let Ok(target) = Target::parse(address) else {
        return Vec::new();
    };
    if !target.members().is_empty() {
        return Vec::new();
    }
    let Some(root) = target.root() else {
        return Vec::new();
    };
    let mut canvases = BTreeSet::new();
    for row in snapshot.symbols() {
        if row.root() != root {
            continue;
        }
        let SymbolScope::Canvas(canvas) = row.scope() else {
            continue;
        };
        if !matches!(
            row.category(),
            SymbolCategory::GenerationNode | SymbolCategory::TimeMarker
        ) {
            continue;
        }
        canvases.insert(canvas.clone());
    }
    canvases
        .into_iter()
        .filter(|canvas| {
            resolve_in_scope(snapshot, &SymbolScope::Canvas(canvas.clone()), &target).is_ok()
        })
        .collect()
}

fn resolve_reference_chip_internal(
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    source: &str,
    canvas_candidates: Option<&[SymbolId]>,
) -> ReferenceChipResolution {
    let Some(address) = reference_source_address(source) else {
        return missing_reference_resolution(scope, source);
    };
    let Ok(target) = Target::parse(address) else {
        return missing_reference_resolution(scope, address);
    };
    if let Ok(resolved) = resolve_in_scope(snapshot, scope, &target) {
        let label = chip_label(&resolved);
        return ReferenceChipResolution {
            accessibility_label: format!("{} {label}", category_name(resolved.category())),
            label,
            preview: Some(reference_detail(&resolved)),
            category: reference_category(resolved.category()),
            state: ReferenceChipState::CurrentCanvas,
            locate_scope: resolved.scope().clone(),
        };
    }
    let computed;
    let candidates = match canvas_candidates {
        Some(candidates) => candidates,
        None => {
            computed = reference_canvas_candidates(snapshot, source);
            computed.as_slice()
        }
    };
    if candidates.is_empty() {
        return missing_reference_resolution(scope, address);
    }
    if let [canvas] = candidates {
        let canvas_scope = SymbolScope::Canvas(canvas.clone());
        let Ok(resolved) = resolve_in_scope(snapshot, &canvas_scope, &target) else {
            return missing_reference_resolution(scope, address);
        };
        let canvas_name = canvas.as_str();
        let base_label = chip_label(&resolved);
        let detail = reference_detail(&resolved);
        return ReferenceChipResolution {
            label: format!("{canvas_name} / {base_label}"),
            accessibility_label: format!(
                "{canvas_name} / {} {base_label}",
                category_name(resolved.category())
            ),
            preview: Some(
                t!(
                    "agent.transcript.reference_canvas_preview",
                    canvas = canvas_name,
                    detail = detail
                )
                .into_owned(),
            ),
            category: reference_category(resolved.category()),
            state: ReferenceChipState::OtherCanvas(canvas.clone()),
            locate_scope: canvas_scope,
        };
    }
    let canvases = candidates.to_vec();
    let names = canvases
        .iter()
        .map(SymbolId::as_str)
        .collect::<Vec<_>>()
        .join(localized_list_separator());
    let preview = t!(
        "agent.transcript.reference_ambiguous_preview",
        canvases = names
    )
    .into_owned();
    ReferenceChipResolution {
        label: address.to_owned(),
        accessibility_label: format!("{address} · {preview}"),
        preview: Some(preview),
        category: ReferenceCategory::Unknown,
        state: ReferenceChipState::Ambiguous(canvases.clone()),
        locate_scope: canvases
            .first()
            .map(|canvas| SymbolScope::Canvas(canvas.clone()))
            .unwrap_or_else(|| scope.clone()),
    }
}

fn missing_reference_resolution(scope: &SymbolScope, address: &str) -> ReferenceChipResolution {
    let preview = t!(
        "agent.transcript.reference_missing_preview",
        address = address
    )
    .into_owned();
    ReferenceChipResolution {
        label: address.to_owned(),
        accessibility_label: invalid_reference_label(address),
        preview: Some(preview),
        category: ReferenceCategory::Unknown,
        state: ReferenceChipState::Missing,
        locate_scope: scope.clone(),
    }
}

fn chip_label(resolved: &ResolvedTarget) -> String {
    let mut name = resolved.display_path().to_owned();
    if let Some(selector) = resolved.selector_label() {
        let label = selector_label_text(selector);
        if !label.is_empty() {
            name = format!("{name} · {label}");
        }
    }
    name
}

fn reference_detail(resolved: &ResolvedTarget) -> String {
    resolved
        .summary()
        .or_else(|| resolved.description())
        .unwrap_or_else(|| resolved.address())
        .to_owned()
}

pub(crate) type ReferenceClick = dyn Fn(&str, &SymbolScope, Option<&[SymbolId]>, &mut Window, &mut App);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InlineReferenceSegment {
    Text(String),
    Reference(String),
}

pub(crate) fn parse_inline_reference_segments(source: &str) -> Vec<InlineReferenceSegment> {
    let code = code_ranges(source);
    let range = 0..source.len();
    let mut references = project_model::scan_references(source, std::slice::from_ref(&range))
        .filter(|reference| {
            reference.is_braced()
                && reference_source_address(reference.text()).is_some()
                && !inside_code(&code, &reference.span())
        })
        .collect::<Vec<_>>();
    references.sort_by_key(|reference| reference.span().start);
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    for reference in references {
        let span = reference.span();
        if span.start < cursor || span.end > source.len() {
            continue;
        }
        let Some(prefix) = source.get(cursor..span.start) else {
            continue;
        };
        if !prefix.is_empty() {
            segments.push(InlineReferenceSegment::Text(prefix.to_owned()));
        }
        segments.push(InlineReferenceSegment::Reference(reference.text().to_owned()));
        cursor = span.end;
    }
    if let Some(rest) = source.get(cursor..)
        && !rest.is_empty()
    {
        segments.push(InlineReferenceSegment::Text(rest.to_owned()));
    }
    if segments.is_empty() && !source.is_empty() {
        segments.push(InlineReferenceSegment::Text(source.to_owned()));
    }
    segments
}

pub(crate) fn has_inline_reference(source: &str) -> bool {
    let code = code_ranges(source);
    let range = 0..source.len();
    project_model::scan_references(source, std::slice::from_ref(&range)).any(|reference| {
        reference.is_braced()
            && reference_source_address(reference.text()).is_some()
            && !inside_code(&code, &reference.span())
    })
}

pub(crate) fn fence_marker(line: &str) -> Option<char> {
    let marker = line.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let run = line.chars().take_while(|ch| *ch == marker).count();
    (run >= 3).then_some(marker)
}

fn inline_code_ranges(line: &str, base: usize, ranges: &mut Vec<Range<usize>>) {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let open = index;
        let mut run = 0;
        while index + run < bytes.len() && bytes[index + run] == b'`' {
            run += 1;
        }
        let mut search = index + run;
        let mut close = None;
        while search < bytes.len() {
            if bytes[search] == b'`' {
                let mut close_run = 0;
                while search + close_run < bytes.len() && bytes[search + close_run] == b'`' {
                    close_run += 1;
                }
                if close_run == run {
                    close = Some(search + close_run);
                    break;
                }
                search += close_run;
            } else {
                search += 1;
            }
        }
        match close {
            Some(end) => {
                ranges.push(base + open..base + end);
                index = end;
            }
            None => index += run,
        }
    }
}

fn code_ranges(source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut fence: Option<char> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        let end = offset + line.len();
        offset = end;
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if fence.is_some() {
            if let Some(active) = fence
                && fence_marker(trimmed) == Some(active)
            {
                fence = None;
            }
            ranges.push(start..end);
            continue;
        }
        if indent >= 4 || line.starts_with('\t') {
            ranges.push(start..end);
            continue;
        }
        if let Some(marker) = fence_marker(trimmed) {
            fence = Some(marker);
            ranges.push(start..end);
            continue;
        }
        inline_code_ranges(line, start, &mut ranges);
    }
    ranges
}

fn inside_code(ranges: &[Range<usize>], span: &Range<usize>) -> bool {
    ranges
        .iter()
        .any(|range| range.start <= span.start && span.end <= range.end)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineReferenceNeighbor {
    Boundary,
    Reference,
    Text(char),
}

fn inline_reference_punctuation_hugs(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(
            ch,
            '，' | '。'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '】'
                | '》'
                | '」'
                | '』'
                | '”'
                | '’'
                | '…'
                | '—'
                | '·'
                | '～'
        )
}

fn inline_reference_opening_hugs(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '“' | '‘'
    )
}

pub(crate) fn inline_reference_leading_margin(
    neighbor: InlineReferenceNeighbor,
    cx: &App,
) -> Pixels {
    let gap = cx.global::<AppTheme>().style.space.field_detail_gap;
    match neighbor {
        InlineReferenceNeighbor::Boundary => Pixels::ZERO,
        InlineReferenceNeighbor::Reference => gap,
        InlineReferenceNeighbor::Text(ch) => {
            if ch.is_whitespace() || inline_reference_opening_hugs(ch) {
                Pixels::ZERO
            } else {
                gap
            }
        }
    }
}

pub(crate) fn inline_reference_trailing_margin(
    neighbor: InlineReferenceNeighbor,
    cx: &App,
) -> Pixels {
    let gap = cx.global::<AppTheme>().style.space.field_detail_gap;
    match neighbor {
        InlineReferenceNeighbor::Boundary | InlineReferenceNeighbor::Reference => Pixels::ZERO,
        InlineReferenceNeighbor::Text(ch) => {
            if ch.is_whitespace() || inline_reference_punctuation_hugs(ch) {
                Pixels::ZERO
            } else {
                gap
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineReferenceChip {
    address: String,
    label: String,
    accessibility_label: String,
    preview: Option<String>,
    category: ReferenceCategory,
    invalid: bool,
    warning: bool,
    locate_scope: SymbolScope,
    ambiguous: Option<Vec<SymbolId>>,
}

impl InlineReferenceChip {
    pub(crate) fn resolve(
        source: &str,
        snapshot: Option<&project_model::SemanticSnapshot>,
        scope: &SymbolScope,
        canvas_candidates: Option<&[SymbolId]>,
    ) -> Self {
        let address = reference_source_address(source).unwrap_or(source);
        let Some(snapshot) = snapshot else {
            return Self {
                address: address.to_owned(),
                label: address.to_owned(),
                accessibility_label: invalid_reference_label(address),
                preview: None,
                category: ReferenceCategory::Unknown,
                invalid: false,
                warning: false,
                locate_scope: scope.clone(),
                ambiguous: None,
            };
        };
        let resolution =
            resolve_reference_chip_internal(snapshot, scope, source, canvas_candidates);
        let (invalid, warning, ambiguous) = match &resolution.state {
            ReferenceChipState::Missing => (true, false, None),
            ReferenceChipState::Ambiguous(canvases) => (false, true, Some(canvases.clone())),
            ReferenceChipState::CurrentCanvas | ReferenceChipState::OtherCanvas(_) => {
                (false, false, None)
            }
        };
        Self {
            address: address.to_owned(),
            label: resolution.label,
            accessibility_label: resolution.accessibility_label,
            preview: resolution.preview,
            category: resolution.category,
            invalid,
            warning,
            locate_scope: resolution.locate_scope,
            ambiguous,
        }
    }

    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    pub(crate) fn into_chip_element(
        self,
        id: ElementId,
        on_click: Option<Rc<ReferenceClick>>,
        inline: bool,
    ) -> AnyElement {
        let Self {
            address,
            label,
            accessibility_label,
            preview,
            category,
            invalid,
            warning,
            locate_scope,
            ambiguous,
        } = self;
        let chip = ReferenceChip::new(id, label, accessibility_label, category)
            .invalid(invalid)
            .warning(warning)
            .when(inline, ReferenceChip::inline)
            .when_some(preview, |chip, preview| chip.preview(preview));
        match on_click {
            Some(handler) => {
                chip.on_click(move |_, window, cx| {
                    (handler.as_ref())(
                        &address,
                        &locate_scope,
                        ambiguous.as_deref(),
                        window,
                        cx,
                    )
                })
                .into_any_element()
            }
            None => chip.into_any_element(),
        }
    }
}

pub(crate) fn resolve_inline_reference(
    source: &str,
    snapshot: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
) -> InlineReferenceChip {
    InlineReferenceChip::resolve(source, Some(snapshot), scope, None)
}

pub fn reference_chips(
    id_prefix: &str,
    sources: &[String],
    snapshot: Option<&project_model::SemanticSnapshot>,
    scope: &SymbolScope,
    on_click: Option<Rc<ReferenceClick>>,
) -> Option<AnyElement> {
    reference_chips_with_canvas_candidates(id_prefix, sources, snapshot, scope, None, on_click)
}

pub(crate) fn reference_chips_with_canvas_candidates(
    id_prefix: &str,
    sources: &[String],
    snapshot: Option<&project_model::SemanticSnapshot>,
    scope: &SymbolScope,
    canvas_candidates: Option<&[Vec<SymbolId>]>,
    on_click: Option<Rc<ReferenceClick>>,
) -> Option<AnyElement> {
    if sources.is_empty() {
        return None;
    }
    let mut occurrences: HashMap<&str, usize> = HashMap::new();
    let chips = sources.iter().enumerate().map(|(index, source)| {
        let address = reference_source_address(source).unwrap_or(source);
        let cached = canvas_candidates
            .and_then(|all| all.get(index))
            .map(Vec::as_slice);
        let resolved = InlineReferenceChip::resolve(source, snapshot, scope, cached);
        let occurrence = occurrences.entry(address).or_default();
        *occurrence += 1;
        let identifier = if *occurrence == 1 {
            format!("{id_prefix}-{address}")
        } else {
            format!("{id_prefix}-{address}-{occurrence}")
        };
        resolved.into_chip_element(ElementId::Name(identifier.into()), on_click.clone(), false)
    });
    Some(
        h_flex()
            .flex_wrap()
            .min_w_0()
            .gap_1()
            .children(chips)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, ElementId, IntoElement, ParentElement as _, Pixels, Render, SharedString,
        Styled as _, TestAppContext, Window, div, px, size,
    };
    use project_model::{
        CreativeDefaults, Diagnostic, DiagnosticCode, DiagnosticError, SemanticSnapshot,
        SemanticUpdate, Severity, SourceFile, SymbolCategory, SymbolId, SymbolScope, parse_source,
        update_snapshot,
    };
    use rich_text::{ReferenceCategory, ReferenceDisposition};
    use rust_i18n::t;
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        InlineReferenceChip, InlineReferenceSegment, MENTION_LIMIT, MentionAcceptance,
        MentionCandidate, MentionCandidateKind, MentionPicker, MentionState, ReferenceChip,
        ReferenceChipState, ReferenceSelectorMode, candidate_badge, candidate_group_label,
        completion, diagnostic_key, diagnostic_message, format_diagnostic,
        format_diagnostic_error, has_inline_reference, mention_hint_actions,
        parse_inline_reference_segments, reopen_closed_chip_for_refinement,
        reopen_closed_chip_for_refinement_in_scope, reference_addresses, reference_at_offset,
        reference_catalog_for, reference_catalog_for_canvas, reference_chips,
        reference_display_name, reference_preview, resolve_reference_chip,
        rewrite_reference_selector, with_description_only, without_document_references,
    };

    const LINXIAO: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#;

    const VIDEO_NODE: &str = r#"<video-gen id="shot" name="镜头">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>镜头</prompt>
</video-gen>
"#;

    fn candidate(label: &str, address: &str) -> MentionCandidate {
        MentionCandidate {
            label: label.to_owned(),
            address: address.to_owned(),
            insert_text: format!("@{{{address}}}"),
            preview: String::new(),
            category: SymbolCategory::Entity,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
            child_count: 1,
            has_selectors: true,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    fn symbol_candidate(
        label: &str,
        address: &str,
        child_count: usize,
        has_selectors: bool,
    ) -> MentionCandidate {
        MentionCandidate {
            label: label.to_owned(),
            address: address.to_owned(),
            insert_text: format!("@{{{address}}}"),
            preview: String::new(),
            category: SymbolCategory::Entity,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
            child_count,
            has_selectors,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        }
    }

    fn snapshot_with_sources(sources: &[(&str, &str)]) -> SemanticSnapshot {
        let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
        for (path, text) in sources {
            update = update.with_file(parse_source(
                SourceFile::new(
                    (*path).to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(text.as_bytes()),
                ),
                None,
            ));
        }
        update_snapshot(None, update)
    }

    fn reference_snapshot() -> SemanticSnapshot {
        snapshot_with_sources(&[("entities/linxiao.xml", LINXIAO)])
    }

    fn mention_snapshot() -> SemanticSnapshot {
        snapshot_with_sources(&[
            ("entities/linxiao.xml", LINXIAO),
            ("canvases/main/nodes/shot.xml", VIDEO_NODE),
        ])
    }

    fn picker_state(breadcrumb: &str) -> MentionState {
        let mut state = MentionState::default();
        state.refresh_with_breadcrumb(
            vec![MentionCandidate {
                label: "林霄".to_owned(),
                address: "entity/linxiao".to_owned(),
                insert_text: "@{entity/linxiao}".to_owned(),
                preview: "主角，左眉尾有一道浅疤".to_owned(),
                category: SymbolCategory::Entity,
                kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
                child_count: 1,
                has_selectors: true,
                parent_label: None,
                is_selector: false,
                match_ranges: Vec::new(),
                pinyin_only: false,
            }],
            0..6,
            Some(SharedString::from(breadcrumb.to_owned())),
        );
        state
    }

    fn install_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    struct PickerHost {
        state: MentionState,
        width: Pixels,
    }

    impl Render for PickerHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(self.width)
                .child(MentionPicker::new("mention-picker-test", &self.state))
        }
    }

    fn picker_id(suffix: &str) -> ElementId {
        ElementId::Name(SharedString::from(format!("mention-picker-test-{suffix}")))
    }

    fn row_id(address: &str) -> ElementId {
        ElementId::Name(SharedString::from(format!("mention-picker-test-{address}")))
    }

    #[test]
    fn template_and_scope_candidates_use_distinct_groups_and_badges() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let template = MentionCandidate {
            label: "Character profile".to_owned(),
            address: "template:character/profile".to_owned(),
            insert_text: "@template:character/profile".to_owned(),
            preview: "Profile".to_owned(),
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::Template {
                id: "character/profile".to_owned(),
                kind: app::TemplateKind::Drafting,
                scope: app::TemplateScope::Builtin,
            },
            child_count: 0,
            has_selectors: false,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        };
        let scope = MentionCandidate::category_entry(
            "template",
            "Templates",
            "@template:",
            "Browse templates",
        );
        let badge = candidate_badge(template.kind()).expect("template badge");
        assert!(badge.contains(&t!("file_tree.template.kind.drafting").into_owned()));
        assert!(badge.contains(&t!("file_tree.template.scope.builtin").into_owned()));
        assert_eq!(candidate_badge(scope.kind()), Some("→".to_owned()));
        assert_ne!(
            candidate_group_label(template.kind()),
            candidate_group_label(scope.kind())
        );
    }

    #[test]
    fn arrow_keys_wrap_through_the_candidate_window() {
        let mut state = MentionState::default();
        state.refresh(
            vec![
                candidate("A", "a"),
                candidate("B", "b"),
                candidate("C", "c"),
            ],
            2..7,
        );
        state.move_up();
        assert_eq!(state.selected().map(MentionCandidate::label), Some("C"));
        state.move_down();
        assert_eq!(state.selected().map(MentionCandidate::label), Some("A"));
        state.move_down();
        assert_eq!(state.selected().map(MentionCandidate::label), Some("B"));
    }

    #[test]
    fn state_keeps_every_candidate_up_to_the_limit() {
        let mut state = MentionState::default();
        let candidates = (0..25)
            .map(|index| candidate(&format!("Hero {index}"), &format!("entity/hero-{index}")))
            .collect();
        state.refresh(candidates, 0..3);
        assert_eq!(state.candidates().len(), 25);
        state.select(24);
        assert_eq!(
            state.selected().map(MentionCandidate::address),
            Some("entity/hero-24")
        );
    }

    #[test]
    fn page_keys_move_by_a_page_and_home_and_end_jump_to_the_ends() {
        let mut state = MentionState::default();
        let candidates = (0..30)
            .map(|index| candidate(&format!("Hero {index}"), &format!("entity/hero-{index}")))
            .collect();
        state.refresh(candidates, 0..3);
        state.move_page_down(8);
        assert_eq!(state.selected_index(), 8);
        state.move_page_down(8);
        assert_eq!(state.selected_index(), 16);
        state.move_page_up(8);
        assert_eq!(state.selected_index(), 8);
        state.move_page_down(100);
        assert_eq!(state.selected_index(), 29);
        state.move_page_up(100);
        assert_eq!(state.selected_index(), 0);
        state.move_to_last();
        assert_eq!(state.selected_index(), 29);
        state.move_to_first();
        assert_eq!(state.selected_index(), 0);
    }

    #[gpui_kit::test]
    fn more_results_row_appears_at_the_limit(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_theme(cx);
        let mut state = MentionState::default();
        let candidates = (0..MENTION_LIMIT)
            .map(|index| {
                symbol_candidate(
                    &format!("Hero {index}"),
                    &format!("entity/hero-{index}"),
                    0,
                    false,
                )
            })
            .collect();
        state.refresh(candidates, 0..1);
        assert_eq!(state.candidates().len(), MENTION_LIMIT);
        let (_, window) = cx.add_window_view(|_, _| PickerHost {
            state,
            width: px(420.),
        });
        window.simulate_resize(size(px(420.), px(20000.)));
        window.update(|window, cx| window.render_frame(cx));
        let more = window.update(|window, _| window.find(picker_id("more-results")).bounds());
        assert!(more.size.height > Pixels::ZERO);
    }

    #[test]
    fn accepting_returns_the_source_range_and_the_insertion_text() {
        let mut state = MentionState::default();
        state.refresh(vec![candidate("A", "a")], 2..7);
        let acceptance = state.acceptance().expect("acceptance");
        assert_eq!(acceptance.range(), &(2..7));
        assert_eq!(acceptance.text(), "@{a}");
    }

    #[test]
    fn slash_and_hash_refine_the_selected_address() {
        let mut state = MentionState::default();
        state.refresh(vec![candidate("A", "a")], 2..7);
        let members = state.refinement('/').expect("members");
        assert_eq!(
            members,
            MentionAcceptance {
                range: 2..7,
                text: "@{a/".to_owned(),
                address: None,
            }
        );
        let selector = state.refinement('#').expect("selector");
        assert_eq!(selector.text(), "@{a#");
    }

    #[test]
    fn refinement_gates_slash_on_children_and_hash_on_selector_support() {
        let mut leaf = MentionState::default();
        leaf.refresh(vec![symbol_candidate("Leaf", "a/leaf", 0, true)], 0..1);
        assert!(leaf.refinement('/').is_none());
        assert_eq!(
            leaf.refinement('#')
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{a/leaf#".to_owned())
        );
        let mut branch = MentionState::default();
        branch.refresh(vec![symbol_candidate("Branch", "a", 2, false)], 0..1);
        assert_eq!(
            branch
                .refinement('/')
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{a/".to_owned())
        );
        assert!(branch.refinement('#').is_none());
    }

    #[test]
    fn selector_candidates_carry_localized_descriptions_and_flags() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let snapshot = reference_snapshot();
        let result = completion(&snapshot, "@{linxiao#", "@{linxiao#".len());
        let descriptions = result
            .candidates()
            .iter()
            .map(|candidate| (candidate.label().to_owned(), candidate.preview().to_owned()))
            .collect::<Vec<_>>();
        assert_eq!(
            descriptions,
            vec![
                ("#name".to_owned(), "Name only".to_owned()),
                ("#summary".to_owned(), "Summary text only".to_owned()),
                ("#desc".to_owned(), "Description text only".to_owned()),
                ("#anchor".to_owned(), "English anchor only".to_owned()),
                ("#image".to_owned(), "Primary image only".to_owned()),
            ]
        );
        assert!(
            result
                .candidates()
                .iter()
                .all(MentionCandidate::is_selector)
        );
        assert!(
            result
                .candidates()
                .iter()
                .all(|candidate| candidate.child_count() == 0)
        );
        assert!(
            result
                .candidates()
                .iter()
                .all(|candidate| !candidate.has_selectors())
        );
        assert_eq!(
            result.breadcrumb().cloned(),
            Some(SharedString::from("林霄 · #"))
        );
    }

    #[test]
    fn without_document_references_keeps_entities_and_templates() {
        let entity = MentionCandidate::symbol_fixture("Hero", "hero");
        let document = MentionCandidate {
            label: "Script".to_owned(),
            address: "script".to_owned(),
            insert_text: "@{script}".to_owned(),
            preview: String::new(),
            category: SymbolCategory::Document,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Document),
            child_count: 1,
            has_selectors: true,
            parent_label: None,
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        };
        let section = MentionCandidate {
            label: "#s01".to_owned(),
            address: "script/s01".to_owned(),
            insert_text: "@{script/s01}".to_owned(),
            preview: String::new(),
            category: SymbolCategory::Section,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Section),
            child_count: 0,
            has_selectors: true,
            parent_label: Some("Script".to_owned()),
            is_selector: false,
            match_ranges: Vec::new(),
            pinyin_only: false,
        };
        let template = MentionCandidate::template_fixture(
            "character/profile",
            app::TemplateKind::Drafting,
            app::TemplateScope::Builtin,
        );
        let filtered =
            without_document_references(vec![entity.clone(), document, section, template.clone()]);
        assert_eq!(filtered, vec![entity, template]);
    }

    #[test]
    fn description_only_candidates_follow_visual_entities_and_variants() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let snapshot = snapshot_with_sources(&[
            (
                "entities/hero.xml",
                r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Base"><desc>Base look.</desc></variant>
  <variant id="elder" name="Elder"><desc>Elder look.</desc></variant>
</entity>
"#,
            ),
            (
                "entities/inn.xml",
                r#"<entity id="inn" kind="location" name="Inn">
  <variant id="default" name="Night"><desc>Night look.</desc></variant>
</entity>
"#,
            ),
            (
                "entities/lantern.xml",
                r#"<entity id="lantern" kind="prop" name="Lantern">
  <variant id="default" name="Lit"><desc>Lit look.</desc></variant>
</entity>
"#,
            ),
            (
                "entities/ink.xml",
                r#"<entity id="ink" kind="style" name="Ink">
  <variant id="default" name="Soft"><desc>Soft look.</desc></variant>
</entity>
"#,
            ),
            (
                "entities/custom.xml",
                r#"<entity id="custom" kind="other" name="Custom">
  <variant id="default" name="Plain"><desc>Plain look.</desc></variant>
</entity>
"#,
            ),
            (
                "entities/narrator.xml",
                r#"<entity id="narrator" kind="voice" name="Narrator">
  <variant id="default" name="Calm"><desc>Calm voice.</desc></variant>
</entity>
"#,
            ),
        ]);
        let roots = completion(&snapshot, "@{", 2).candidates().to_vec();
        let expanded = with_description_only(&snapshot, roots);
        let mut index = 0;
        while index < expanded.len() {
            let candidate = &expanded[index];
            if candidate.address() == "narrator" {
                assert!(
                    expanded
                        .get(index + 1)
                        .is_none_or(|next| next.address() != "narrator#desc")
                );
                index += 1;
                continue;
            }
            let description_only = &expanded[index + 1];
            assert_eq!(
                description_only.label(),
                format!("{} · description only", candidate.label())
            );
            assert_eq!(
                description_only.address(),
                format!("{}#desc", candidate.address())
            );
            assert_eq!(
                description_only.insert_text(),
                format!("@{{{}#desc}}", candidate.address())
            );
            assert_eq!(
                description_only.preview(),
                "Adds the description only, without a reference image"
            );
            index += 2;
        }
        let selectors = completion(&snapshot, "@{hero#", "@{hero#".len());
        assert_eq!(
            with_description_only(&snapshot, selectors.candidates().to_vec()),
            selectors.candidates().to_vec()
        );
        let variants = completion(&snapshot, "@{hero/", "@{hero/".len())
            .candidates()
            .to_vec();
        let expanded = with_description_only(&snapshot, variants);
        let variant_index = expanded
            .iter()
            .position(|candidate| candidate.address() == "hero/elder")
            .expect("variant candidate");
        assert_eq!(expanded[variant_index].label(), "Elder");
        assert_eq!(
            expanded[variant_index + 1].insert_text(),
            "@{hero/elder#desc}"
        );
        assert_eq!(
            expanded[variant_index + 1].label(),
            "Elder · description only"
        );
    }

    #[test]
    fn reopening_a_closed_chip_requires_an_existing_refinement_target() {
        let snapshot = mention_snapshot();
        let entity = "甲 @{linxiao}";
        let reopened = reopen_closed_chip_for_refinement(&snapshot, entity, entity.len(), '/')
            .expect("entity has variant children");
        let open = entity.find("@{").expect("chip start");
        assert_eq!(reopened.restore_start(), open);
        assert_eq!(reopened.restore_text(), "@{linxiao}");
        assert_eq!(reopened.acceptance().range(), &(open..entity.len()));
        assert_eq!(reopened.acceptance().text(), "@{linxiao/");
        assert!(reopen_closed_chip_for_refinement(&snapshot, entity, entity.len(), '#').is_some());

        let leaf = "@{linxiao/elder}";
        assert!(reopen_closed_chip_for_refinement(&snapshot, leaf, leaf.len(), '/').is_none());
        assert!(reopen_closed_chip_for_refinement(&snapshot, leaf, leaf.len(), '#').is_some());

        let node = "@{shot}";
        let canvas = SymbolScope::canvas(SymbolId::parse("main").expect("canvas id"));
        assert!(
            reopen_closed_chip_for_refinement_in_scope(
                &snapshot,
                &canvas,
                node,
                node.len(),
                '/'
            )
            .is_none()
        );
        assert!(
            reopen_closed_chip_for_refinement_in_scope(
                &snapshot,
                &canvas,
                node,
                node.len(),
                '#'
            )
            .is_some()
        );

        let closed_selector = "@{linxiao#desc}";
        let reopened_selector = reopen_closed_chip_for_refinement(
            &snapshot,
            closed_selector,
            closed_selector.len(),
            '/',
        )
        .expect("the selector target has variant children");
        assert_eq!(reopened_selector.acceptance().text(), "@{linxiao/");
        assert_eq!(reopened_selector.restore_text(), "@{linxiao#desc}");
        let reopened_hash = reopen_closed_chip_for_refinement(
            &snapshot,
            closed_selector,
            closed_selector.len(),
            '#',
        )
        .expect("the selector target supports selectors");
        assert_eq!(reopened_hash.acceptance().text(), "@{linxiao#");
        assert_eq!(reopened_hash.restore_text(), "@{linxiao#desc}");

        let spaced = "@{linxiao} ";
        assert!(reopen_closed_chip_for_refinement(&snapshot, spaced, spaced.len(), '/').is_none());
        assert!(reopen_closed_chip_for_refinement(&snapshot, "plain text", 10, '/').is_none());
        assert!(reopen_closed_chip_for_refinement(&snapshot, "@{linxiao", 9, '/').is_none());
    }

    #[test]
    fn escape_restore_survives_child_refresh_and_clears_on_accept_or_range_change() {
        let mut state = MentionState::default();
        state.refresh(vec![candidate("林霄", "linxiao")], 0..9);
        state.set_reopen_restore(0, "@{linxiao}".to_owned());
        assert_eq!(
            state.escape_restore(),
            Some(MentionAcceptance {
                range: 0..9,
                text: "@{linxiao}".to_owned(),
                address: None,
            })
        );
        state.refresh(
            vec![symbol_candidate("少年", "linxiao/default", 0, true)],
            0..10,
        );
        assert_eq!(
            state.escape_restore(),
            Some(MentionAcceptance {
                range: 0..10,
                text: "@{linxiao}".to_owned(),
                address: None,
            })
        );
        state.refresh(
            vec![symbol_candidate("少年", "linxiao/default", 0, true)],
            2..10,
        );
        assert!(state.escape_restore().is_none());

        state.set_reopen_restore(2, "@{linxiao}".to_owned());
        let acceptance = state.acceptance().expect("acceptance");
        assert_eq!(acceptance.text(), "@{linxiao/default}");
        assert!(state.escape_restore().is_none());

        state.set_reopen_restore(2, "@{linxiao}".to_owned());
        state.clear();
        assert!(state.escape_restore().is_none());
    }

    #[test]
    fn step_back_navigation_tracks_parent_paths_and_empty_filters() {
        let snapshot = mention_snapshot();
        let root_members = completion(&snapshot, "@{linxiao/", "@{linxiao/".len());
        assert_eq!(
            root_members.breadcrumb().cloned(),
            Some(SharedString::from("林霄"))
        );
        assert_eq!(
            root_members
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{".to_owned())
        );
        assert!(root_members.can_step_back_on_left());

        let variant_members = completion(&snapshot, "@{linxiao/elder/", "@{linxiao/elder/".len());
        assert_eq!(
            variant_members.breadcrumb().cloned(),
            Some(SharedString::from("林霄 / 老年"))
        );
        assert_eq!(
            variant_members
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{linxiao/".to_owned())
        );
        assert!(variant_members.can_step_back_on_left());

        let filtered = completion(
            &snapshot,
            "@{linxiao/elder/foo",
            "@{linxiao/elder/foo".len(),
        );
        assert!(!filtered.can_step_back_on_left());
        assert_eq!(
            filtered
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{linxiao/".to_owned())
        );

        let root_selector = completion(&snapshot, "@{linxiao#", "@{linxiao#".len());
        assert_eq!(
            root_selector.breadcrumb().cloned(),
            Some(SharedString::from("林霄 · #"))
        );
        assert_eq!(
            root_selector
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{linxiao/".to_owned())
        );
        assert!(root_selector.can_step_back_on_left());

        let variant_selector = completion(&snapshot, "@{linxiao/elder#", "@{linxiao/elder#".len());
        assert_eq!(
            variant_selector.breadcrumb().cloned(),
            Some(SharedString::from("林霄 / 老年 · #"))
        );
        assert_eq!(
            variant_selector
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{linxiao/".to_owned())
        );
        assert!(variant_selector.can_step_back_on_left());

        let filtered_selector = completion(&snapshot, "@{linxiao#d", "@{linxiao#d".len());
        assert!(!filtered_selector.can_step_back_on_left());
        assert_eq!(
            filtered_selector
                .step_back()
                .map(|acceptance| acceptance.text().to_owned()),
            Some("@{linxiao/".to_owned())
        );
    }

    #[test]
    fn descendant_candidates_during_top_level_search_show_their_parent_path() {
        let snapshot = reference_snapshot();
        let result = completion(&snapshot, "@{老年", "@{老年".len());
        let candidate = result
            .candidates()
            .iter()
            .find(|candidate| candidate.address() == "linxiao/elder")
            .expect("variant match");
        assert_eq!(candidate.parent_label(), Some("林霄"));
        assert_eq!(candidate.child_count(), 0);
        assert!(candidate.has_selectors());
    }

    #[test]
    fn dismissing_clears_the_candidates_and_range() {
        let mut state = MentionState::default();
        state.refresh(vec![candidate("A", "a")], 2..7);
        state.clear();
        assert!(!state.is_active());
        assert!(state.acceptance().is_none());
    }

    #[test]
    fn reference_scanning_reports_complete_and_incomplete_sources() {
        assert_eq!(
            reference_addresses("甲 @{linxiao} 乙 @{lin"),
            vec!["@{linxiao}".to_owned(), "@{lin".to_owned()]
        );
    }

    #[test]
    fn reference_offsets_are_byte_positions_in_unicode_sources() {
        let source = "甲 @{linxiao} 乙";
        let start = source.find("@{").expect("reference start");
        assert_eq!(
            reference_at_offset(source, start).as_deref(),
            Some("@{linxiao}")
        );
        assert_eq!(
            reference_at_offset(source, start + 4).as_deref(),
            Some("@{linxiao}")
        );
        assert!(reference_at_offset(source, start + 10).is_none());
        assert!(reference_at_offset("", 0).is_none());
    }

    #[test]
    fn diagnostic_keys_strip_the_project_model_prefix_once() {
        assert_eq!(
            diagnostic_key("project_model.ref.root_missing"),
            "semantic_diagnostics.project_model.ref.root_missing"
        );
        assert_eq!(
            diagnostic_key("invalid_xml"),
            "semantic_diagnostics.project_model.invalid_xml"
        );
        assert_eq!(
            diagnostic_key("providers.parameter_invalid"),
            "semantic_diagnostics.providers.parameter_invalid"
        );
    }

    #[test]
    fn provider_schema_diagnostic_codes_have_localized_messages() {
        for code in [
            "providers.parameter_invalid",
            "providers.parameter_unknown",
            "providers.parameter_missing",
            "providers.parameter_combination",
            "providers.parameter_invalid_default",
            "providers.schema_unavailable",
            "providers.slot_unavailable",
            "providers.slot_count",
            "providers.slot_media_type",
            "providers.negative_prompt_unsupported",
            "providers.mutually_exclusive_roles",
            "project_model.prompt.language",
            "project_model.prompt.asset_language",
            "project_model.prompt.frame_line",
            "project_model.prompt.key_order",
            "project_model.prompt.markup",
            "project_model.prompt.too_long",
        ] {
            let diagnostic = Diagnostic::new(
                DiagnosticCode::new(code),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("resolution")
            .with_value("768p")
            .with_expected("720p");
            for locale in [
                crate::i18n::LocalePreference::En,
                crate::i18n::LocalePreference::ZhCn,
            ] {
                let _locale_guard = crate::i18n::scope_locale(locale, None);
                let message = format_diagnostic(&diagnostic);
                assert!(!message.contains("%{"), "{code}: {message}");
                assert!(
                    !message.contains("could not be checked")
                        && !message.contains("无法检查该引用"),
                    "{code}: {message}"
                );
            }
        }
    }

    #[test]
    fn format_diagnostic_renders_provider_parameter_details() {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_invalid"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("resolution")
        .with_label("Resolution")
        .with_value("768p")
        .with_allowed_values(vec![
            "4k".to_owned(),
            "1080p".to_owned(),
            "720p".to_owned(),
            "360p".to_owned(),
        ]);
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
            assert_eq!(
                format_diagnostic(&diagnostic),
                "Resolution 768p 当前模型不支持，可选：4k、1080p、720p、360p"
            );
        }
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
            assert_eq!(
                format_diagnostic(&diagnostic),
                "Resolution \"768p\" is not supported by the current model; allowed: 4k, 1080p, 720p, 360p"
            );
        }
        let range = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_invalid"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("steps")
        .with_value("99")
        .with_expected("1–10");
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            format_diagnostic(&range),
            "steps \"99\" is not supported by the current model; allowed: 1–10"
        );
    }

    #[test]
    fn unlabelled_provider_parameter_fields_use_localized_parameter_names() {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_invalid"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("resolution")
        .with_value("768p")
        .with_allowed_values(vec!["1080p".to_owned(), "720p".to_owned()]);
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
            assert_eq!(
                format_diagnostic(&diagnostic),
                "分辨率 768p 当前模型不支持，可选：1080p、720p"
            );
        }
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
            assert_eq!(
                format_diagnostic(&diagnostic),
                "Resolution \"768p\" is not supported by the current model; allowed: 1080p, 720p"
            );
        }
        let error = app::AppError::builder(app::ErrorCode::from_static(
            "providers.parameter_invalid",
        ))
        .param("parameter", "resolution")
        .param("value", "768p")
        .param("allowed_values", "1080p, 720p")
        .build();
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            format_diagnostic_error(&error),
            "分辨率 768p 当前模型不支持，可选：1080p、720p"
        );
        let fallback = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_unknown"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("custom-param");
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            format_diagnostic(&fallback),
            "Unknown parameter \"custom-param\""
        );
    }

    #[test]
    fn every_diagnostic_code_resolves_to_a_localized_message() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            diagnostic_message("project_model.ref.root_missing"),
            "The referenced object was not found"
        );
        assert_eq!(
            diagnostic_message("project_model.invalid_xml"),
            "The XML source is invalid"
        );
        assert_ne!(
            diagnostic_message("project_model.ref.unknown_code"),
            "translation missing"
        );
    }

    #[test]
    fn provider_schema_codes_resolve_without_parameters() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        for code in [
            "providers.parameter_invalid",
            "providers.parameter_unknown",
            "providers.parameter_missing",
            "providers.parameter_combination",
            "providers.parameter_invalid_default",
            "providers.schema_unavailable",
            "providers.slot_unavailable",
            "providers.slot_count",
            "providers.slot_media_type",
            "providers.negative_prompt_unsupported",
            "providers.mutually_exclusive_roles",
            "project_model.prompt.language",
            "project_model.prompt.asset_language",
            "project_model.prompt.frame_line",
            "project_model.prompt.key_order",
            "project_model.prompt.markup",
            "project_model.prompt.too_long",
        ] {
            let message = diagnostic_message(code);
            assert!(!message.contains("%{"), "{code}: {message}");
            assert!(!message.contains("could not be checked"), "{code}: {message}");
        }
    }

    #[test]
    fn format_diagnostic_interpolates_the_parameter_field() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("invalid_parameter"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("aspect_ratio");
        let message = format_diagnostic(&diagnostic);
        assert_eq!(message, "Parameter \"aspect_ratio\" is invalid");

        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let missing_prompt = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("prompt");
        assert_eq!(format_diagnostic(&missing_prompt), "缺少必填参数“提示词”");
    }

    #[test]
    fn format_diagnostic_renders_provider_failures() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let plain = Diagnostic::new(
            DiagnosticCode::RUN_FAILURE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_error(DiagnosticError::new("providers.bad_response"));
        let expected =
            "The provider returned an unreadable response. Try again, or switch models if it repeats.";
        assert_eq!(format_diagnostic(&plain), expected);

        let wrapped = Diagnostic::new(
            DiagnosticCode::RUN_FAILURE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_error(
            DiagnosticError::new("plugins.trap").with_domain_code("providers.bad_response"),
        );
        assert_eq!(format_diagnostic(&wrapped), expected);

        let detailed = Diagnostic::new(
            DiagnosticCode::RUN_FAILURE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_error(
            DiagnosticError::new("plugins.trap")
                .with_domain_code("providers.bad_response")
                .with_detail_key("providers.colab.media_too_large"),
        );
        assert_eq!(
            format_diagnostic(&detailed),
            "The reference media exceeds the size limit. Use a smaller image, video or audio file."
        );

        let unknown = Diagnostic::new(
            DiagnosticCode::RUN_FAILURE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_error(DiagnosticError::new("providers.result_unknown"));
        assert_eq!(
            format_diagnostic(&unknown),
            "The result status is unknown. Check the provider console before retrying."
        );

        let quoted = Diagnostic::new(
            DiagnosticCode::RUN_FAILURE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_error(
            DiagnosticError::new("providers.bad_response").with_external_message("raw body"),
        );
        assert_eq!(
            format_diagnostic(&quoted),
            format!("{expected} · “raw body”")
        );
    }

    #[test]
    fn format_diagnostic_interpolates_field_and_expected() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("manifest.invalid_value"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("resolution")
        .with_expected("720p");
        let message = format_diagnostic(&diagnostic);
        assert!(message.contains("resolution"), "{message}");
        assert!(message.contains("720p"), "{message}");
        assert!(!message.contains("%{"), "{message}");
    }

    #[test]
    fn format_diagnostic_error_interpolates_error_params() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let error = app::AppError::builder(app::ErrorCode::from_static(
            "project_model.invalid_parameter",
        ))
        .param("field", "aspect_ratio")
        .build();
        let message = format_diagnostic_error(&error);
        assert!(message.contains("aspect_ratio"), "{message}");
        assert!(!message.contains("%{"), "{message}");
    }

    #[test]
    fn diagnostic_message_never_leaks_placeholders() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        for code in [
            "project_model.invalid_parameter",
            "project_model.manifest.invalid_value",
            "project_model.xml.unknown_attribute",
            "project_model.duplicate_id",
            "project_model.identity.invalid_alias",
            "project_model.identity.duplicate_search_name",
            "project_model.manifest.unknown_key",
            "project_model.manifest.required_field",
            "project_model.manifest.read_only_field",
            "project_model.unknown",
        ] {
            let message = diagnostic_message(code);
            assert!(!message.contains("%{"), "{message}");
        }
    }

    #[test]
    fn format_diagnostic_never_leaks_a_missing_parameter_placeholder() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("manifest.invalid_value"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("resolution");
        let message = format_diagnostic(&diagnostic);
        assert!(!message.contains("%{"), "{message}");
        assert!(!message.contains("resolution"), "{message}");
    }

    #[test]
    fn reference_display_name_resolves_symbols_and_falls_back_to_the_raw_address() {
        let snapshot = reference_snapshot();
        assert_eq!(
            reference_display_name(&snapshot, "@{linxiao}"),
            Some("林霄".to_owned())
        );
        assert_eq!(
            reference_display_name(&snapshot, "@{linxiao/elder}"),
            Some("林霄 · 老年".to_owned())
        );
        assert_eq!(
            reference_display_name(&snapshot, "@{missing}"),
            Some("missing".to_owned())
        );
        assert_eq!(
            reference_display_name(&snapshot, "@{林}"),
            Some("林".to_owned())
        );
        assert_eq!(reference_display_name(&snapshot, "plain text"), None);
        assert_eq!(reference_display_name(&snapshot, "甲 @{linxiao}"), None);
    }

    #[test]
    fn reference_display_name_accepts_sources_extracted_after_unicode_text() {
        let snapshot = reference_snapshot();
        let sources = reference_addresses("甲 @{linxiao} 乙");
        assert_eq!(sources.len(), 1);
        assert_eq!(
            reference_display_name(&snapshot, &sources[0]),
            Some("林霄".to_owned())
        );
    }

    #[gpui_kit::test]
    fn narrow_header_keeps_its_width_above_the_shortcut_footer(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        install_theme(cx);
        let state = picker_state(
            "角色 › 林霄 · 少年 · 第一幕 · 雨夜客栈 · 远处灯火 · 完整路径 · 更长的面包屑",
        );
        let (_, window) = cx.add_window_view(|_, _| PickerHost {
            state,
            width: px(220.),
        });
        window.update(|window, cx| window.render_frame(cx));
        let popover = window.update(|window, _| window.find("mention-picker-test").bounds());
        let title = window.update(|window, _| window.find(picker_id("title")).bounds());
        let count = window.update(|window, _| window.find(picker_id("count")).bounds());
        let hint = window.update(|window, _| window.find(picker_id("hint")).bounds());
        assert_eq!(popover.size.width, px(220.));
        assert!(title.size.width > Pixels::ZERO);
        assert!(title.size.height > Pixels::ZERO);
        assert!(count.size.width > Pixels::ZERO);
        assert!(count.origin.x >= title.right());
        assert!(count.right() <= popover.right());
        assert!(title.bottom() <= hint.origin.y);
        assert!(hint.size.height > title.size.height);
        assert!(hint.origin.x >= popover.origin.x);
        assert!(hint.bottom() <= popover.bottom());
        assert!(hint.right() <= popover.right());
    }

    #[gpui_kit::test]
    fn preview_is_separated_from_the_last_row_by_a_divider_and_padding(cx: &mut TestAppContext) {
        install_theme(cx);
        let state = picker_state("角色");
        let (_, window) = cx.add_window_view(|_, _| PickerHost {
            state,
            width: px(420.),
        });
        window.update(|window, cx| window.render_frame(cx));
        let popover = window.update(|window, _| window.find("mention-picker-test").bounds());
        let last_row = window.update(|window, _| window.find(row_id("entity/linxiao")).bounds());
        let preview = window.update(|window, _| window.find(picker_id("preview")).bounds());
        let preview_name =
            window.update(|window, _| window.find(picker_id("preview-name")).bounds());
        let preview_address =
            window.update(|window, _| window.find(picker_id("preview-address")).bounds());
        let preview_text =
            window.update(|window, _| window.find(picker_id("preview-text")).bounds());
        let app_theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        assert_eq!(
            preview.origin.y - last_row.bottom(),
            app_theme.style.space.control_gap
        );
        assert!(preview_name.origin.y - preview.origin.y >= app_theme.style.space.control_gap);
        assert!(preview_address.origin.y >= preview_name.bottom());
        assert!(preview_text.origin.y >= preview_address.bottom());
        assert!(preview.right() <= popover.right());
        assert!(preview_name.right() <= popover.right());
        assert!(preview_address.right() <= popover.right());
        assert!(preview_text.right() <= popover.right());
    }

    #[gpui_kit::test]
    fn long_labels_and_addresses_stay_inside_the_callers_width(cx: &mut TestAppContext) {
        install_theme(cx);
        let long_address = format!("entity/{}", "segment/".repeat(80));
        let mut state = MentionState::default();
        state.refresh_with_breadcrumb(
            vec![MentionCandidate {
                label: "极长候选名称".repeat(40),
                address: long_address.clone(),
                insert_text: format!("@{{{long_address}}}"),
                preview: "极长的预览文本".repeat(80),
                category: SymbolCategory::Entity,
                kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
                child_count: 0,
                has_selectors: true,
                parent_label: None,
                is_selector: false,
                match_ranges: Vec::new(),
                pinyin_only: false,
            }],
            0..6,
            Some(SharedString::from("角色")),
        );
        let (_, window) = cx.add_window_view(|_, _| PickerHost {
            state,
            width: px(280.),
        });
        window.update(|window, cx| window.render_frame(cx));
        let popover = window.update(|window, _| window.find("mention-picker-test").bounds());
        let row = window.update(|window, _| window.find(row_id(&long_address)).bounds());
        let preview = window.update(|window, _| window.find(picker_id("preview")).bounds());
        let preview_name =
            window.update(|window, _| window.find(picker_id("preview-name")).bounds());
        let preview_address =
            window.update(|window, _| window.find(picker_id("preview-address")).bounds());
        let preview_text =
            window.update(|window, _| window.find(picker_id("preview-text")).bounds());
        assert_eq!(popover.size.width, px(280.));
        assert!(row.right() <= popover.right());
        assert!(preview.right() <= popover.right());
        assert!(preview_name.right() <= popover.right());
        assert!(preview_address.right() <= popover.right());
        assert!(preview_text.right() <= popover.right());
    }

    #[test]
    fn rewrites_reference_selector_modes_preserving_variant_and_wrapper() {
        assert_eq!(
            rewrite_reference_selector("@hero/battle#desc", ReferenceSelectorMode::FullAsset),
            Some("@hero/battle".to_owned())
        );
        assert_eq!(
            rewrite_reference_selector("@hero/battle", ReferenceSelectorMode::DescriptionOnly),
            Some("@hero/battle#desc".to_owned())
        );
        assert_eq!(
            rewrite_reference_selector(
                "@{hero/battle#desc}",
                ReferenceSelectorMode::PrimaryImageOnly
            ),
            Some("@{hero/battle#image}".to_owned())
        );
        assert_eq!(
            ReferenceSelectorMode::from_reference("@hero/battle#desc"),
            ReferenceSelectorMode::DescriptionOnly
        );
        assert_eq!(
            ReferenceSelectorMode::from_reference("@{hero#image}"),
            ReferenceSelectorMode::PrimaryImageOnly
        );
        assert_eq!(
            ReferenceSelectorMode::from_reference("@hero"),
            ReferenceSelectorMode::FullAsset
        );
    }

    #[test]
    fn mention_hint_actions_follow_the_candidate_state() {
        use super::MentionHintAction::*;
        assert_eq!(mention_hint_actions(None), vec![Preview, Insert, Close]);
        let plain = symbol_candidate("Plain", "entity/plain", 0, false);
        assert_eq!(
            mention_hint_actions(Some(&plain)),
            vec![Preview, Insert, Close]
        );
        let selectable = symbol_candidate("Selectable", "entity/selectable", 0, true);
        assert_eq!(
            mention_hint_actions(Some(&selectable)),
            vec![Preview, Selector, Insert, Close]
        );
        let branch = symbol_candidate("Branch", "entity/branch", 2, true);
        assert_eq!(
            mention_hint_actions(Some(&branch)),
            vec![Preview, Expand, Selector, Insert, Close]
        );
        let mut selector = symbol_candidate("#name", "entity/branch#name", 0, false);
        selector.is_selector = true;
        assert_eq!(
            mention_hint_actions(Some(&selector)),
            vec![Preview, Insert, Back, Close]
        );
        assert_eq!(Expand.keys(), &["/", "→"]);
        assert_eq!(Back.keys(), &["←"]);
    }

    #[gpui_kit::test]
    fn invalid_reference_chip_keeps_its_invalid_label(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_theme(cx);
        struct ChipHost;
        impl Render for ChipHost {
            fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                ReferenceChip::new(
                    "invalid-chip",
                    "missing",
                    "Invalid reference: missing",
                    ReferenceCategory::Unknown,
                )
                .invalid(true)
            }
        }
        let (_, window) = cx.add_window_view(|_, _| ChipHost);
        window.update(|window, cx| window.render_frame(cx));
        let chip = window.update(|window, _| window.find("invalid-chip"));
        assert_eq!(chip.label(), Some("Invalid reference: missing"));
        assert_eq!(
            ReferenceChip::new("chip", "missing", "", ReferenceCategory::Unknown)
                .invalid(true)
                .effective_accessibility_label(),
            SharedString::from("Invalid reference missing")
        );
        assert!(ReferenceChip::new("chip", "missing", "", ReferenceCategory::Unknown)
            .invalid(true)
            .effective_preview()
            .is_some());
    }

    #[test]
    fn reference_catalog_deduplicates_repeated_sources() {
        let snapshot = reference_snapshot();
        let sources = vec![
            "@{entity/linxiao}".to_string(),
            "@{entity/linxiao}".to_string(),
            "@{entity/missing}".to_string(),
            "@{entity/missing}".to_string(),
        ];
        let catalog = reference_catalog_for(&snapshot, &sources);
        assert_eq!(catalog.len(), snapshot.symbols().count() + 2);
        assert!(catalog.display("@{entity/linxiao}").is_some());
        assert!(catalog
            .display("@{entity/missing}")
            .is_some_and(|display| display.open_hint.is_some()));
    }

    fn canvas_with_media(src: &str, label: Option<&str>) -> app::CanvasDocument {
        let mut media = app::MediaContent::new(src.to_owned()).expect("media");
        if let Some(label) = label {
            media = media.with_label(label.to_owned()).expect("label");
        }
        let node = app::CanvasNode::new(
            app::NodeId::parse("image-node").expect("node id"),
            app::CanvasNodeData::Media(media),
            app::Point::new(0.0, 0.0).expect("point"),
        );
        app::CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![node])
            .expect("nodes")
    }

    #[test]
    fn reference_catalog_for_canvas_uses_canvas_media_node_labels() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let snapshot = snapshot_with_sources(&[]);
        let canvas = canvas_with_media(
            "media/imports/image856e46abcdef.webp",
            Some(" 苏白_成年_素色上衣长裤 "),
        );
        let sources = vec![
            "@{media:imports/image856e46abcdef.webp}".to_owned(),
            "@{media:imports/image856e46abcdef.webp#first}".to_owned(),
            "@{media:imports/image856e46abcdef.webp#image}".to_owned(),
        ];
        let catalog = reference_catalog_for_canvas(&snapshot, &sources, Some(&canvas));
        let bare = catalog.display(&sources[0]).expect("bare display");
        assert_eq!(bare.name, "苏白_成年_素色上衣长裤");
        assert_eq!(bare.category, ReferenceCategory::Media);
        assert_eq!(bare.disposition, ReferenceDisposition::Valid);
        assert_eq!(bare.accessibility_label, "Media 苏白_成年_素色上衣长裤");
        let first = catalog.display(&sources[1]).expect("selector display");
        assert_eq!(first.name, "苏白_成年_素色上衣长裤 · First frame");
        assert_eq!(first.category, ReferenceCategory::Media);
        assert_eq!(first.disposition, ReferenceDisposition::Valid);
        let image = catalog.display(&sources[2]).expect("image selector display");
        assert_eq!(image.name, "苏白_成年_素色上衣长裤 · Image");
        let without_canvas = reference_catalog_for_canvas(&snapshot, &sources[..1], None);
        let fallback = without_canvas
            .display(&sources[0])
            .expect("fallback display");
        assert_eq!(fallback.name, "image856e46abcdef.webp");
        let unlabeled = canvas_with_media("media/imports/image856e46abcdef.webp", None);
        let without_label =
            reference_catalog_for_canvas(&snapshot, &sources[..1], Some(&unlabeled));
        let fallback = without_label
            .display(&sources[0])
            .expect("unlabeled display");
        assert_eq!(fallback.name, "image856e46abcdef.webp");
    }
    const SCOPED_VIDEO_NODE: &str = r#"<video-gen id="ep01-shot02" name="镜头名">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>雨夜镜头</prompt>
</video-gen>
"#;

    const SCOPED_POSTER_NODE: &str = r#"<image-gen id="poster" name="雨夜海报">
  <params provider="studio" model="image-preview" />
  <prompt>海报</prompt>
</image-gen>
"#;

    const SCOPED_SHARED_NODE: &str = r#"<image-gen id="shared-shot" name="共用镜头">
  <params provider="studio" model="image-preview" />
  <prompt>共用</prompt>
</image-gen>
"#;

    const SCOPED_LONG_ENTITY: &str = r#"<entity id="rainy-night-inn-keeper" kind="character" name="雨夜客栈老板娘年轻时的秘密手稿与旧照收藏档案">
  <variant id="default" name="青年">
    <desc>穿青色布衣，手持旧照。</desc>
  </variant>
</entity>
"#;

    fn scoped_canvas(name: &str) -> SymbolScope {
        SymbolScope::Canvas(SymbolId::parse(name).expect("canvas id"))
    }

    fn scoped_reference_snapshot() -> SemanticSnapshot {
        snapshot_with_sources(&[
            ("entities/linxiao.xml", LINXIAO),
            ("entities/rainy-night-inn-keeper.xml", SCOPED_LONG_ENTITY),
            (
                "canvases/ep01/nodes/ep01-shot02.xml",
                SCOPED_VIDEO_NODE,
            ),
            (
                "canvases/ep01/results/ep01-shot02.json",
                r#"{"version":2,"node":"ep01-shot02","src":"media/outputs/ep01-shot02.mp4"}"#,
            ),
            ("canvases/scene01/nodes/poster.xml", SCOPED_POSTER_NODE),
            ("canvases/a/nodes/shared-shot.xml", SCOPED_SHARED_NODE),
            ("canvases/b/nodes/shared-shot.xml", SCOPED_SHARED_NODE),
        ])
    }

    #[test]
    fn reference_chips_resolve_current_other_ambiguous_and_missing_targets() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let snapshot = scoped_reference_snapshot();
        let ep01 = scoped_canvas("ep01");

        let current = resolve_reference_chip(&snapshot, &ep01, "@{ep01-shot02#at=95%}");
        assert_eq!(current.state(), &ReferenceChipState::CurrentCanvas);
        assert!(current.label().starts_with("镜头名 · "), "{}", current.label());
        assert!(!current.label().starts_with("ep01 / "), "{}", current.label());
        assert_eq!(current.locate_scope(), &ep01);
        assert_eq!(current.category(), ReferenceCategory::Generation);
        assert_eq!(
            current.accessibility_label(),
            format!("Generation {}", current.label())
        );

        let global = resolve_reference_chip(&snapshot, &ep01, "@{linxiao}");
        assert_eq!(global.state(), &ReferenceChipState::CurrentCanvas);
        assert_eq!(global.label(), "林霄");
        assert_eq!(global.locate_scope(), &SymbolScope::Global);
        assert_eq!(global.accessibility_label(), "Entity 林霄");

        let other = resolve_reference_chip(&snapshot, &ep01, "@{poster}");
        assert_eq!(
            other.state(),
            &ReferenceChipState::OtherCanvas(SymbolId::parse("scene01").expect("canvas"))
        );
        assert_eq!(other.label(), "scene01 / 雨夜海报");
        assert_eq!(
            other.accessibility_label(),
            "scene01 / Generation 雨夜海报"
        );
        assert!(
            other.preview().is_some_and(|preview| preview.contains("scene01")),
            "{:?}",
            other.preview()
        );
        assert_eq!(other.locate_scope(), &scoped_canvas("scene01"));
        assert!(
            reference_preview(&snapshot, &ep01, "@{poster}")
                .is_some_and(|preview| preview.contains("scene01"))
        );
        let here = resolve_reference_chip(&snapshot, &scoped_canvas("scene01"), "@{poster}");
        assert_eq!(here.state(), &ReferenceChipState::CurrentCanvas);
        assert_eq!(here.label(), "雨夜海报");
        assert_eq!(here.locate_scope(), &scoped_canvas("scene01"));

        let ambiguous = resolve_reference_chip(&snapshot, &ep01, "@{shared-shot}");
        assert_eq!(
            ambiguous.state(),
            &ReferenceChipState::Ambiguous(vec![
                SymbolId::parse("a").expect("canvas"),
                SymbolId::parse("b").expect("canvas"),
            ])
        );
        assert_eq!(ambiguous.label(), "shared-shot");
        assert_eq!(
            ambiguous.preview(),
            Some("Found on several canvases: a, b")
        );
        assert_eq!(
            ambiguous.accessibility_label(),
            "shared-shot · Found on several canvases: a, b"
        );
        assert_eq!(ambiguous.locate_scope(), &scoped_canvas("a"));

        let missing = resolve_reference_chip(&snapshot, &ep01, "@{missing-shot}");
        assert_eq!(missing.state(), &ReferenceChipState::Missing);
        assert_eq!(missing.label(), "missing-shot");
        assert!(
            missing
                .preview()
                .is_some_and(|preview| preview.contains("Reference not found")),
            "{:?}",
            missing.preview()
        );
        assert!(missing.accessibility_label().contains("missing-shot"));
        assert!(reference_preview(&snapshot, &ep01, "@{missing-shot}").is_none());

        let warning = ReferenceChip::new(
            "ambiguous-chip",
            "shared-shot",
            "Found on several canvases: a, b",
            ReferenceCategory::Unknown,
        )
        .warning(true)
        .preview("Found on several canvases: a, b");
        assert!(warning.warning);
        assert!(!warning.invalid);
        assert_eq!(
            warning.effective_preview().as_deref(),
            Some("shared-shot · Found on several canvases: a, b")
        );
        let warning_fallback =
            ReferenceChip::new("ambiguous-fallback", "shared-shot", "", ReferenceCategory::Unknown)
                .warning(true);
        assert_eq!(
            warning_fallback.effective_accessibility_label(),
            SharedString::from("shared-shot")
        );
        let long_tooltip = ReferenceChip::new(
            "long-tooltip",
            "rainy-night-inn-keeper",
            "Entity rainy-night-inn-keeper",
            ReferenceCategory::Entity,
        )
        .preview("雨夜客栈的旧日记录");
        assert_eq!(
            long_tooltip.effective_preview().as_deref(),
            Some("rainy-night-inn-keeper · 雨夜客栈的旧日记录")
        );
    }

    #[gpui_kit::test]
    fn reference_chip_click_carries_resolved_scope_and_ambiguity(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_theme(cx);
        let snapshot = scoped_reference_snapshot();
        let captured = Rc::new(RefCell::new(Vec::<(
            String,
            SymbolScope,
            Option<Vec<SymbolId>>,
        )>::new()));
        let host_captured = captured.clone();
        let (_, window) = cx.add_window_view(move |_, _| {
            struct ClickHost {
                snapshot: SemanticSnapshot,
                captured: Rc<RefCell<Vec<(String, SymbolScope, Option<Vec<SymbolId>>)>>>,
            }
            impl Render for ClickHost {
                fn render(
                    &mut self,
                    _window: &mut Window,
                    _cx: &mut Context<Self>,
                ) -> impl IntoElement {
                    let snapshot = self.snapshot.clone();
                    let captured = self.captured.clone();
                    let sources = vec!["@{poster}".to_owned(), "@{shared-shot}".to_owned()];
                    div().w(px(420.)).child(
                        reference_chips(
                            "click-fixture",
                            &sources,
                            Some(&snapshot),
                            &scoped_canvas("ep01"),
                            Some(Rc::new(move |source, scope, ambiguous, _, _| {
                                captured.borrow_mut().push((
                                    source.to_owned(),
                                    scope.clone(),
                                    ambiguous.map(|canvases| canvases.to_vec()),
                                ));
                            })),
                        )
                        .unwrap_or_else(|| div().into_any_element()),
                    )
                }
            }
            ClickHost {
                snapshot,
                captured: host_captured,
            }
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("click-fixture-poster", cx);
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("click-fixture-shared-shot", cx);
        });
        let captured = captured.borrow();
        assert_eq!(captured.len(), 2, "{captured:?}");
        assert_eq!(captured[0].0, "poster");
        assert_eq!(captured[0].1, scoped_canvas("scene01"));
        assert_eq!(captured[0].2, None);
        assert_eq!(captured[1].0, "shared-shot");
        assert_eq!(captured[1].1, scoped_canvas("a"));
        assert_eq!(
            captured[1].2,
            Some(vec![
                SymbolId::parse("a").expect("canvas"),
                SymbolId::parse("b").expect("canvas"),
            ])
        );
    }

    #[gpui_kit::test]
    fn long_reference_chip_keeps_a_readable_minimum_width(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_theme(cx);
        let snapshot = scoped_reference_snapshot();
        let (_, window) = cx.add_window_view(move |_, _| {
            struct NarrowChips {
                snapshot: SemanticSnapshot,
            }
            impl Render for NarrowChips {
                fn render(
                    &mut self,
                    _window: &mut Window,
                    _cx: &mut Context<Self>,
                ) -> impl IntoElement {
                    let sources = vec![
                        "@{rainy-night-inn-keeper}".to_owned(),
                        "@{ep01-shot02#at=95%}".to_owned(),
                    ];
                    div().w(px(220.)).child(
                        reference_chips(
                            "narrow",
                            &sources,
                            Some(&self.snapshot),
                            &scoped_canvas("ep01"),
                            None,
                        )
                        .unwrap_or_else(|| div().into_any_element()),
                    )
                }
            }
            NarrowChips { snapshot }
        });
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, _| {
            let long = window.find("narrow-rainy-night-inn-keeper");
            let bounds = long.bounds();
            assert!(
                bounds.size.width >= px(48.),
                "long reference chip collapsed: {:?}",
                bounds.size.width
            );
            assert!(
                bounds.size.width <= px(232.),
                "long reference chip overflowed: {:?}",
                bounds.size.width
            );
            let second = window
                .try_find("narrow-ep01-shot02#at=95%")
                .expect("the selector chip stays rendered");
            assert!(
                second.bounds().origin.y > bounds.origin.y,
                "chips should wrap onto a second line: {:?} vs {:?}",
                bounds,
                second.bounds()
            );
        });
    }

    #[gpui_kit::test]
    fn inline_reference_chip_fits_paragraph_line_height_and_hugs_boundaries(
        cx: &mut TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_theme(cx);
        let body_line_height = cx.update(|cx| {
            let theme = cx.global::<super::AppTheme>();
            crate::design::scaled(
                theme
                    .style
                    .typography(super::TypographyRole::Body, theme.style.default_size)
                    .line_height,
                cx,
            )
        });
        let gap = cx.update(|cx| {
            cx.global::<super::AppTheme>()
                .style
                .space
                .field_detail_gap
        });
        let margins = cx.update(|cx| {
            (
                super::inline_reference_leading_margin(
                    super::InlineReferenceNeighbor::Text(' '),
                    cx,
                ),
                super::inline_reference_trailing_margin(
                    super::InlineReferenceNeighbor::Text('.'),
                    cx,
                ),
                super::inline_reference_leading_margin(
                    super::InlineReferenceNeighbor::Text('a'),
                    cx,
                ),
            )
        });
        assert_eq!(margins.0, Pixels::ZERO);
        assert_eq!(margins.1, Pixels::ZERO);
        assert_eq!(margins.2, gap);
        struct InlineChipHost;
        impl Render for InlineChipHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().w(px(320.)).child(
                    div().flex().items_center().child(
                        ReferenceChip::new(
                            "inline-chip",
                            "林霄",
                            "Entity 林霄",
                            ReferenceCategory::Entity,
                        )
                        .inline(),
                    ),
                )
            }
        }
        let (_, window) = cx.add_window_view(|_, _| InlineChipHost);
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, _| {
            let bounds = window.find("inline-chip").bounds();
            assert!(
                bounds.size.height <= body_line_height,
                "inline chip height {:?} exceeds line height {:?}",
                bounds.size.height,
                body_line_height
            );
        });
    }

    #[test]
    fn inline_reference_parser_resolves_states_and_leaves_code_and_partial_plain() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let snapshot = scoped_reference_snapshot();
        let ep01 = scoped_canvas("ep01");
        let resolved = InlineReferenceChip::resolve(
            "@{ep01-shot02#at=95%}",
            Some(&snapshot),
            &ep01,
            None,
        );
        assert!(!resolved.invalid);
        assert!(!resolved.warning);
        assert!(!resolved.label.is_empty());
        let ambiguous =
            InlineReferenceChip::resolve("@{shared-shot}", Some(&snapshot), &ep01, None);
        assert!(ambiguous.warning);
        assert!(!ambiguous.invalid);
        assert!(
            ambiguous
                .preview
                .as_deref()
                .is_some_and(|preview| preview.contains("a, b"))
        );
        let missing =
            InlineReferenceChip::resolve("@{missing-shot}", Some(&snapshot), &ep01, None);
        assert!(missing.invalid);
        assert!(!missing.warning);
        assert!(
            missing
                .preview
                .as_deref()
                .is_some_and(|preview| preview.contains("missing-shot"))
        );
        let mixed = parse_inline_reference_segments("见 @{linxiao} 与 @{partial");
        assert_eq!(
            mixed,
            vec![
                InlineReferenceSegment::Text("见 ".to_owned()),
                InlineReferenceSegment::Reference("@{linxiao}".to_owned()),
                InlineReferenceSegment::Text(" 与 @{partial".to_owned()),
            ]
        );
        assert!(has_inline_reference("见 @{linxiao}"));
        assert!(!has_inline_reference("见 @{partial"));
        let code = parse_inline_reference_segments(
            "`@{linxiao}`\n\n```\n@{linxiao}\n```\n\n    @{linxiao}\n",
        );
        assert!(
            code.iter()
                .all(|segment| matches!(segment, InlineReferenceSegment::Text(_))),
            "{code:?}"
        );
    }

}
