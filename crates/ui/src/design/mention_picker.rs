use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
};
use project_model::{
    CompletionItem, CompletionQuery, SelectorLabel, SymbolCategory, Target, resolve,
};
use rich_text::{
    ReferenceCatalog, ReferenceCategory, ReferenceDisplay, ReferenceDisposition, ReferenceSpan,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, TypographyRole};

use super::icons::{Concept, concept};
use super::scroll_region::contain_vertical_scroll;
use super::{Row, typography};
use crate::builtin_names::{builtin_template_description, builtin_template_name};

pub const MENTION_LIMIT: usize = 50;
pub const MENTION_WINDOW: usize = 8;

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
    CanvasOutput {
        reference: app::MentionCandidateRef,
    },
    CanvasFile {
        path: app::WorkspacePath,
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
        }
    }
}

impl MentionCandidate {
    pub fn from_completion(item: &CompletionItem) -> Self {
        Self {
            label: item.label().to_owned(),
            address: item.canonical_address().to_owned(),
            insert_text: item.insert_text().to_owned(),
            preview: item.preview().to_owned(),
            category: item.category(),
            kind: MentionCandidateKind::Symbol(item.category()),
        }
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
        }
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
                })
            }
            app::MentionCandidateRef::CanvasFile { path } => Some(Self {
                label: item.label().to_owned(),
                address: format!("canvas:{}", path.as_str()),
                insert_text: format!("@canvas:{}", path.as_str()),
                preview: detail,
                category: SymbolCategory::Project,
                kind: MentionCandidateKind::CanvasFile { path: path.clone() },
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
            }),
            app::MentionCandidateRef::AssetDirectory { path } => Some(Self {
                label: item.label().to_owned(),
                address: format!("asset:{}", path.as_str()),
                insert_text: format!("@asset:{}/", path.as_str()),
                preview: detail,
                category: SymbolCategory::Project,
                kind: MentionCandidateKind::AssetDirectory { path: path.clone() },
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

    pub fn accessibility_label(&self) -> String {
        format!("{} {}", candidate_kind_label(&self.kind), self.label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionAcceptance {
    range: Range<usize>,
    text: String,
}

impl MentionAcceptance {
    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionState {
    candidates: Vec<MentionCandidate>,
    selected: usize,
    range: Range<usize>,
    breadcrumb: Option<SharedString>,
}

impl MentionState {
    pub fn refresh(&mut self, candidates: Vec<MentionCandidate>, range: Range<usize>) {
        self.candidates = candidates.into_iter().take(MENTION_WINDOW).collect();
        self.range = range;
        self.breadcrumb = None;
        if self.selected >= self.candidates.len() {
            self.selected = 0;
        }
    }

    pub fn refresh_with_breadcrumb(
        &mut self,
        candidates: Vec<MentionCandidate>,
        range: Range<usize>,
        breadcrumb: Option<SharedString>,
    ) {
        self.candidates = candidates.into_iter().take(MENTION_WINDOW).collect();
        self.range = range;
        self.breadcrumb = breadcrumb;
        if self.selected >= self.candidates.len() {
            self.selected = 0;
        }
    }

    pub fn breadcrumb(&self) -> Option<&SharedString> {
        self.breadcrumb.as_ref()
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn clear(&mut self) {
        self.candidates.clear();
        self.selected = 0;
        self.range = 0..0;
        self.breadcrumb = None;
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

    pub fn acceptance(&self) -> Option<MentionAcceptance> {
        let candidate = self.selected()?;
        Some(MentionAcceptance {
            range: self.range.clone(),
            text: candidate.insert_text().to_owned(),
        })
    }

    pub fn refinement(&self, marker: char) -> Option<MentionAcceptance> {
        let candidate = self.selected()?;
        if !matches!(candidate.kind(), MentionCandidateKind::Symbol(_)) {
            return None;
        }
        Some(MentionAcceptance {
            range: self.range.clone(),
            text: format!("@{{{}{marker}", candidate.address()),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionCompletion {
    candidates: Vec<MentionCandidate>,
    range: Range<usize>,
}

impl MentionCompletion {
    pub fn candidates(&self) -> &[MentionCandidate] {
        &self.candidates
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }
}

pub fn completion(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
    cursor: usize,
) -> MentionCompletion {
    let items = project_model::complete(
        snapshot,
        CompletionQuery::new(source, cursor, MENTION_LIMIT),
    );
    let range = items
        .first()
        .map(|item| item.insertion_range().clone())
        .unwrap_or(0..cursor);
    let candidates = items
        .iter()
        .map(MentionCandidate::from_completion)
        .collect();
    MentionCompletion { candidates, range }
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

pub fn rewrite_reference_selector(
    reference: &str,
    mode: ReferenceSelectorMode,
) -> Option<String> {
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
    let mut spans = Vec::new();
    let mut seen = HashSet::new();
    for row in snapshot.symbols() {
        let source = format!("@{{{}}}", row.address());
        if !seen.insert(source.clone()) {
            continue;
        }
        let display = resolved_display(snapshot, &source).unwrap_or_else(|| {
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
        let display = resolved_display(snapshot, source).unwrap_or_else(|| {
            let address = reference_source_address(source).unwrap_or(source);
            ReferenceDisplay::new(address)
                .category(ReferenceCategory::Unknown)
                .disposition(ReferenceDisposition::Broken)
                .accessibility_label(invalid_reference_label(address))
                .interactive(true)
        });
        spans.push(ReferenceSpan::new(source.clone(), display));
    }
    ReferenceCatalog::from_spans(spans)
}

fn resolved_display(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Option<ReferenceDisplay> {
    let address = reference_source_address(source)?;
    let target = Target::parse(address).ok()?;
    let resolved = resolve(snapshot, &target).ok()?;
    let mut name = resolved.display_path().to_owned();
    if let Some(selector) = resolved.selector_label() {
        let label = selector_label_text(selector);
        if !label.is_empty() {
            name = format!("{name} · {label}");
        }
    }
    Some(
        ReferenceDisplay::new(name)
            .category(reference_category(resolved.category()))
            .accessibility_label(accessibility_label(
                resolved.category(),
                resolved.display_path(),
            ))
            .interactive(true),
    )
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
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            Concept::Canvas
        }
        MentionCandidateKind::AssetFile { .. } => Concept::AssetLibrary,
        MentionCandidateKind::AssetDirectory { .. } => Concept::Folder,
    }
}

fn candidate_kind_label(kind: &MentionCandidateKind) -> String {
    match kind {
        MentionCandidateKind::Symbol(category) => category_name(*category),
        MentionCandidateKind::Category { .. } => t!("agent.mention.group.scopes").into_owned(),
        MentionCandidateKind::Template { .. } => t!("agent.mention.group.templates").into_owned(),
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            t!("agent.mention.group.canvas").into_owned()
        }
        MentionCandidateKind::AssetFile { .. } | MentionCandidateKind::AssetDirectory { .. } => {
            t!("agent.mention.group.assets").into_owned()
        }
    }
}

fn candidate_group_label(kind: &MentionCandidateKind) -> String {
    match kind {
        MentionCandidateKind::Symbol(_) => t!("agent.mention.group.symbols").into_owned(),
        MentionCandidateKind::Category { .. } => t!("agent.mention.group.scopes").into_owned(),
        MentionCandidateKind::Template { .. } => t!("agent.mention.group.templates").into_owned(),
        MentionCandidateKind::CanvasOutput { .. } | MentionCandidateKind::CanvasFile { .. } => {
            t!("agent.mention.group.canvas").into_owned()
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
        MentionCandidateKind::Category { .. }
        | MentionCandidateKind::CanvasFile { .. }
        | MentionCandidateKind::AssetDirectory { .. } => Some("→".to_owned()),
        MentionCandidateKind::Symbol(_)
        | MentionCandidateKind::CanvasOutput { .. }
        | MentionCandidateKind::AssetFile { .. } => None,
    }
}

type RowPick = dyn Fn(usize, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct MentionPicker {
    id: ElementId,
    state: MentionState,
    on_pick: Option<Rc<RowPick>>,
}

impl MentionPicker {
    pub fn new(id: impl Into<ElementId>, state: &MentionState) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            on_pick: None,
        }
    }

    pub fn on_pick(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MentionPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let list_id = ElementId::Name(format!("{}-rows", self.id).into());
        let scroll_state = window.use_keyed_state(list_id.clone(), cx, |_, _| {
            (ScrollHandle::new(), std::cell::Cell::new(None::<usize>))
        });
        let (scroll, previous) = scroll_state.read(cx);
        let scroll = scroll.clone();
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let secondary = theme.colors.text.secondary;
        let header_id = ElementId::Name(format!("{}-header", self.id).into());
        let title_id = ElementId::Name(format!("{}-title", self.id).into());
        let hint_id = ElementId::Name(format!("{}-hint", self.id).into());
        let preview_id = ElementId::Name(format!("{}-preview", self.id).into());
        let preview_name_id = ElementId::Name(format!("{}-preview-name", self.id).into());
        let preview_text_id = ElementId::Name(format!("{}-preview-text", self.id).into());
        let selected = self.state.selected_index();
        let preview = self
            .state
            .selected()
            .map(|candidate| {
                let text = if candidate.preview().is_empty() {
                    candidate.address().to_owned()
                } else {
                    candidate.preview().to_owned()
                };
                (candidate.label().to_owned(), text)
            })
            .unwrap_or_default();
        let visible: Vec<&MentionCandidate> = self
            .state
            .candidates()
            .iter()
            .take(MENTION_WINDOW)
            .collect();
        let show_groups = visible
            .iter()
            .map(|candidate| candidate_group_label(candidate.kind()))
            .collect::<std::collections::HashSet<_>>()
            .len()
            > 1;
        let mut last_group: Option<String> = None;
        let mut rows = Vec::with_capacity(visible.len() + 3);
        for (index, candidate) in visible.into_iter().enumerate() {
            if show_groups {
                let group = candidate_group_label(candidate.kind());
                if last_group.as_deref() != Some(group.as_str()) {
                    rows.push(
                        typography(
                            div().flex_none().pt(theme.style.space.control_gap),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(muted)
                        .child(SharedString::from(group.clone()))
                        .into_any_element(),
                    );
                    last_group = Some(group);
                }
            }
            if index == selected && previous.replace(Some(rows.len())) != Some(rows.len()) {
                scroll.scroll_to_item(rows.len());
            }
            let on_pick = self.on_pick.clone();
            let badge = candidate_badge(candidate.kind());
            let row = Row::new(ElementId::Name(
                format!("{}-{index}-{}", self.id, candidate.address()).into(),
            ))
            .leading(
                Icon::new(concept(candidate_concept(candidate.kind())))
                    .xsmall()
                    .text_color(if index == selected {
                        theme.colors.accent.text
                    } else {
                        muted
                    }),
            )
            .selected(index == selected)
            .region_focused(true)
            .instant_selection()
            .label(candidate.accessibility_label())
            .hide_label()
            .child(
                typography(
                    div().flex_1().min_w_0().truncate(),
                    TypographyRole::Control,
                    size,
                    cx,
                )
                .child(SharedString::from(candidate.label().to_owned())),
            )
            .child(
                typography(
                    div().min_w_0().max_w_1_2().truncate(),
                    TypographyRole::Metadata,
                    size,
                    cx,
                )
                .text_color(muted)
                .child(SharedString::from(candidate.address().to_owned())),
            )
            .when_some(badge, |row, text| {
                row.trailing(
                    Tag::new()
                        .outline()
                        .with_size(Size::XSmall)
                        .child(SharedString::from(text)),
                )
            });
            rows.push(
                div()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .child(match on_pick {
                        Some(handler) => row
                            .on_click(move |_, window, cx| (handler.as_ref())(index, window, cx))
                            .into_any_element(),
                        None => row.into_any_element(),
                    })
                    .into_any_element(),
            );
        }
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
                    .child(
                        typography(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .id(title_id)
                                .test_support(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(secondary)
                        .child(
                            self.state.breadcrumb().cloned().unwrap_or_else(|| {
                                SharedString::from(t!("doc.mention.title").into_owned())
                            }),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .id(list_id)
                    .w_full()
                    .min_h_0()
                    .min_w_0()
                    .max_h(window.viewport_size().height * 0.4)
                    .gap(theme.style.space.control_gap)
                    .track_scroll(&scroll)
                    .overflow_y_scroll()
                    .on_scroll({
                        let scroll = scroll.clone();
                        move |event, window, cx| {
                            contain_vertical_scroll(&scroll, event, window, cx)
                        }
                    })
                    .children(rows),
            )
            .when(!preview.1.is_empty(), |popup| {
                popup.child(
                    v_flex()
                        .id(preview_id)
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.control_gap * 0.5)
                        .pt(theme.style.space.control_gap)
                        .border_t(theme.style.border.divider_width)
                        .border_color(theme.border_hairline())
                        .child(
                            typography(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .id(preview_name_id)
                                    .test_support(),
                                TypographyRole::Control,
                                size,
                                cx,
                            )
                            .child(SharedString::from(preview.0)),
                        )
                        .child(
                            typography(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .id(preview_text_id)
                                    .test_support(),
                                TypographyRole::Metadata,
                                size,
                                cx,
                            )
                            .text_color(muted)
                            .child(SharedString::from(preview.1)),
                        ),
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
                        typography(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .id(hint_id)
                                .test_support(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(muted)
                        .child(t!("doc.mention.hint").into_owned()),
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
            on_click: None,
        }
    }

    pub fn preview(mut self, preview: impl Into<SharedString>) -> Self {
        self.preview = Some(preview.into());
        self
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
        let icon = concept(reference_concept(self.category));
        let chip = Tag::new().outline().with_size(Size::Small).child(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(Icon::new(icon).with_size(Size::XSmall))
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(self.label),
                ),
        );
        let interactive = self.on_click.clone();
        let clickable = interactive.is_some();
        div()
            .id(self.id)
            .test_support()
            .role(if clickable { Role::Button } else { Role::Label })
            .aria_label(self.accessibility_label)
            .when(clickable, |element| element.tab_index(0))
            .when(clickable, |element| {
                element.focus_visible(|style| {
                    style.shadow(
                        theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel),
                    )
                })
            })
            .when_some(self.preview, |element, preview| {
                element.tooltip(move |window, cx| Tooltip::new(preview.clone()).build(window, cx))
            })
            .when_some(interactive, |element, handler| {
                element.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx))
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
    let bare = code.strip_prefix("project_model.").unwrap_or(code);
    format!("semantic_diagnostics.project_model.{bare}")
}

pub fn format_diagnostic(diagnostic: &app::Diagnostic) -> String {
    format_diagnostic_parts(
        diagnostic.code().as_str(),
        diagnostic.field(),
        diagnostic.expected(),
    )
}

pub fn format_diagnostic_error(error: &app::AppError) -> String {
    let field = error_param(error, "field").or_else(|| error_param(error, "parameter"));
    let expected = error_param(error, "expected");
    format_diagnostic_parts(error.code().as_str(), field.as_deref(), expected.as_deref())
}

fn error_param(error: &app::AppError, key: &str) -> Option<String> {
    match error.params().get(key)? {
        app::ParamValue::Text(text) => Some(text.clone()),
        app::ParamValue::Integer(value) => Some(value.to_string()),
        app::ParamValue::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn format_diagnostic_parts(code: &str, field: Option<&str>, expected: Option<&str>) -> String {
    let key = diagnostic_key(code);
    let field = field.filter(|value| !value.is_empty());
    let expected = expected.filter(|value| !value.is_empty());
    let message = match (field, expected) {
        (Some(field), Some(expected)) => t!(&key, field = field, expected = expected).into_owned(),
        (Some(field), None) => t!(&key, field = field).into_owned(),
        (None, Some(expected)) => t!(&key, expected = expected).into_owned(),
        (None, None) => t!(&key).into_owned(),
    };
    if message == key || message.contains("translation missing") {
        return t!("semantic_diagnostics.project_model.unknown", code = code).into_owned();
    }
    if !message.contains("%{") {
        return message;
    }
    let generic_key = format!("{key}_generic");
    let generic = t!(&generic_key).into_owned();
    if generic == generic_key
        || generic.contains("translation missing")
        || generic.contains("%{")
    {
        return t!("semantic_diagnostics.project_model.unknown", code = code).into_owned();
    }
    generic
}

pub fn diagnostic_message(code: &str) -> String {
    format_diagnostic_parts(code, None, None)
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

pub fn reference_preview(
    snapshot: &project_model::SemanticSnapshot,
    source: &str,
) -> Option<String> {
    let address = reference_source_address(source)?;
    let target = Target::parse(address).ok()?;
    let resolved = resolve(snapshot, &target).ok()?;
    Some(
        resolved
            .summary()
            .or_else(|| resolved.description())
            .unwrap_or_else(|| resolved.address())
            .to_owned(),
    )
}

type ReferenceClick = dyn Fn(&str, &mut Window, &mut App);

pub fn reference_chips(
    id_prefix: &str,
    sources: &[String],
    snapshot: Option<&project_model::SemanticSnapshot>,
    on_click: Option<Rc<ReferenceClick>>,
) -> Option<AnyElement> {
    if sources.is_empty() {
        return None;
    }
    let mut occurrences: HashMap<&str, usize> = HashMap::new();
    let chips = sources.iter().map(|source| {
        let address = reference_source_address(source).unwrap_or(source);
        let resolved = snapshot.and_then(|snapshot| chip_display(snapshot, source));
        let label = resolved
            .as_ref()
            .map(|resolved| resolved.name.clone())
            .unwrap_or_else(|| address.to_owned());
        let category = resolved
            .as_ref()
            .map(|resolved| resolved.category)
            .unwrap_or(ReferenceCategory::Unknown);
        let occurrence = occurrences.entry(address).or_default();
        *occurrence += 1;
        let identifier = if *occurrence == 1 {
            format!("{id_prefix}-{address}")
        } else {
            format!("{id_prefix}-{address}-{occurrence}")
        };
        let chip = ReferenceChip::new(
            ElementId::Name(identifier.into()),
            label,
            resolved
                .as_ref()
                .map(|resolved| resolved.accessibility.clone())
                .unwrap_or_else(|| invalid_reference_label(address)),
            category,
        )
        .when_some(
            snapshot.and_then(|snapshot| reference_preview(snapshot, source)),
            |chip, preview| chip.preview(preview),
        );
        match on_click.clone() {
            Some(handler) => {
                let address = address.to_owned();
                chip.on_click(move |_, window, cx| (handler.as_ref())(&address, window, cx))
                    .into_any_element()
            }
            None => chip.into_any_element(),
        }
    });
    Some(
        h_flex()
            .flex_wrap()
            .gap_1()
            .children(chips)
            .into_any_element(),
    )
}

struct ChipDisplay {
    name: String,
    category: ReferenceCategory,
    accessibility: String,
}

fn chip_display(snapshot: &project_model::SemanticSnapshot, source: &str) -> Option<ChipDisplay> {
    let address = reference_source_address(source)?;
    let target = Target::parse(address).ok()?;
    let resolved = resolve(snapshot, &target).ok()?;
    let mut name = resolved.display_path().to_owned();
    if let Some(selector) = resolved.selector_label() {
        let label = selector_label_text(selector);
        if !label.is_empty() {
            name = format!("{name} · {label}");
        }
    }
    Some(ChipDisplay {
        name,
        category: reference_category(resolved.category()),
        accessibility: accessibility_label(resolved.category(), resolved.display_path()),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, ElementId, IntoElement, ParentElement as _, Pixels, Render, SharedString,
        Styled as _, TestAppContext, Window, div, px,
    };
    use project_model::{
        CreativeDefaults, Diagnostic, DiagnosticCode, SemanticSnapshot, SemanticUpdate, Severity,
        SourceFile, SymbolCategory, parse_source, update_snapshot,
    };
    use rust_i18n::t;
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        MentionAcceptance, MentionCandidate, MentionCandidateKind, MentionPicker, MentionState,
        ReferenceSelectorMode, candidate_badge, candidate_group_label, diagnostic_key,
        diagnostic_message, format_diagnostic, format_diagnostic_error, reference_addresses,
        reference_at_offset, reference_catalog_for, reference_display_name,
        rewrite_reference_selector,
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

    fn candidate(label: &str, address: &str) -> MentionCandidate {
        MentionCandidate {
            label: label.to_owned(),
            address: address.to_owned(),
            insert_text: format!("@{{{address}}}"),
            preview: String::new(),
            category: SymbolCategory::Entity,
            kind: MentionCandidateKind::Symbol(SymbolCategory::Entity),
        }
    }

    fn reference_snapshot() -> SemanticSnapshot {
        let source = SourceFile::new(
            "entities/linxiao.xml".to_owned(),
            "rev-1".to_owned(),
            Arc::from(LINXIAO.as_bytes()),
        );
        let update = SemanticUpdate::new()
            .with_defaults(CreativeDefaults::default())
            .with_file(parse_source(source, None));
        update_snapshot(None, update)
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

    fn row_id(index: usize, address: &str) -> ElementId {
        ElementId::Name(SharedString::from(format!(
            "mention-picker-test-{index}-{address}"
        )))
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
                text: "@{a/".to_owned()
            }
        );
        let selector = state.refinement('#').expect("selector");
        assert_eq!(selector.text(), "@{a#");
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
        assert!(message.contains("aspect_ratio"), "{message}");
        assert!(!message.contains("%{field}"), "{message}");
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
        let hint = window.update(|window, _| window.find(picker_id("hint")).bounds());
        assert_eq!(popover.size.width, px(220.));
        assert!(title.size.width > Pixels::ZERO);
        assert!(title.size.height > Pixels::ZERO);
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
        let last_row = window.update(|window, _| window.find(row_id(0, "entity/linxiao")).bounds());
        let preview = window.update(|window, _| window.find(picker_id("preview")).bounds());
        let preview_name =
            window.update(|window, _| window.find(picker_id("preview-name")).bounds());
        let preview_text =
            window.update(|window, _| window.find(picker_id("preview-text")).bounds());
        let app_theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        assert_eq!(
            preview.origin.y - last_row.bottom(),
            app_theme.style.space.control_gap
        );
        assert!(preview_name.origin.y - preview.origin.y >= app_theme.style.space.control_gap);
        assert!(preview_text.origin.y >= preview_name.bottom());
        assert!(preview.right() <= popover.right());
        assert!(preview_name.right() <= popover.right());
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
        let row = window.update(|window, _| window.find(row_id(0, &long_address)).bounds());
        let preview = window.update(|window, _| window.find(picker_id("preview")).bounds());
        let preview_name =
            window.update(|window, _| window.find(picker_id("preview-name")).bounds());
        let preview_text =
            window.update(|window, _| window.find(picker_id("preview-text")).bounds());
        assert_eq!(popover.size.width, px(280.));
        assert!(row.right() <= popover.right());
        assert!(preview.right() <= popover.right());
        assert!(preview_name.right() <= popover.right());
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
            rewrite_reference_selector("@{hero/battle#desc}", ReferenceSelectorMode::PrimaryImageOnly),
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
        assert!(catalog.display("@{entity/missing}").is_some());
    }
}
