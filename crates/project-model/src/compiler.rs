use crate::contracts::{
    Diagnostic, DiagnosticCode, FileDelta, MANIFEST_FILE_NAME, MAX_PROMPT_CHARACTERS,
    MAX_REFERENCE_COUNT, MAX_SLOT_COUNT, MarkdownSourceView, MediaType, NodeKey, ProjectManifest,
    RelatedLocation, STYLE_DEFAULT_MAX_CHARS, SemanticSnapshot, SemanticUpdate, Severity,
    SourceFile, SourceLocation, StoredFile, SymbolCategory, SymbolDetails, SymbolId, SymbolRow,
    SymbolScope, Target, Usage, UsageOrigin, is_valid_scratch_session, media_address,
    selector_text,
};
use crate::graph::DependencyGraph;
use crate::language::SearchForms;
use crate::manifest;
use crate::schema::{self, EntityKind, GenerationKind, MarkerTime};
use crate::storyboard::is_han;
use crate::syntax::{self, Address, ReferenceDiagnosticCode, SelectorValue, TimeMilliseconds};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::slice::from_ref;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UsageSegments {
    pub(crate) root: Range<usize>,
    pub(crate) members: Vec<Range<usize>>,
    pub(crate) selector: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub(crate) struct RawUsage {
    pub(crate) target: Target,
    pub(crate) range: Range<usize>,
    pub(crate) segments: UsageSegments,
    pub(crate) origin: UsageOrigin,
    pub(crate) role: Option<String>,
}

#[derive(Clone, Debug)]
struct PromptInput {
    text: String,
    literal_ranges: Vec<Range<usize>>,
    usages: Vec<RawUsage>,
    decode_xml: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct HeadingCandidate {
    pub(crate) position: usize,
    pub(crate) forms: SearchForms,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedSource {
    pub(crate) scope: SymbolScope,
    pub(crate) text: Arc<str>,
    pub(crate) rows: Vec<SymbolRow>,
    pub(crate) headings: Vec<HeadingCandidate>,
    pub(crate) usages: Vec<RawUsage>,
    pub(crate) media_outputs: Vec<(SymbolId, String, String)>,
    pub(crate) text_outputs: Vec<schema::TextOutput>,
    pub(crate) manifest: Option<ProjectManifest>,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

impl ParsedSource {
    fn new(text: Arc<str>) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceCategory {
    Entity,
    GenerationNode,
    Document,
    MediaOutput,
    TextOutput,
    Manifest,
    Opaque,
}

impl SourceCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entity => "entity",
            Self::GenerationNode => "generation_node",
            Self::Document => "document",
            Self::MediaOutput => "media_output",
            Self::TextOutput => "text_output",
            Self::Manifest => "manifest",
            Self::Opaque => "opaque",
        }
    }
}

pub fn classify_path(path: &str) -> (SymbolScope, SourceCategory) {
    if path == MANIFEST_FILE_NAME {
        return (SymbolScope::Global, SourceCategory::Manifest);
    }
    if path.starts_with("entities/") && path.ends_with(".xml") {
        return (SymbolScope::Global, SourceCategory::Entity);
    }
    if path.starts_with("docs/") && path.ends_with(".md") {
        return (SymbolScope::Global, SourceCategory::Document);
    }
    if let Some(rest) = path.strip_prefix("canvases/")
        && let Some((canvas, tail)) = rest.split_once('/')
        && let Ok(canvas_id) = SymbolId::parse(canvas)
    {
        let scope = SymbolScope::Canvas(canvas_id);
        if let Some(category) = scoped_path_category(tail) {
            return (scope, category);
        }
        return (SymbolScope::Global, SourceCategory::Opaque);
    }
    if let Some(rest) = path.strip_prefix(".openflow/scratch/")
        && let Some((session, tail)) = rest.split_once('/')
        && is_valid_scratch_session(session)
    {
        let scope = SymbolScope::Scratch(session.to_owned());
        if let Some(category) = scoped_path_category(tail) {
            return (scope, category);
        }
        return (SymbolScope::Global, SourceCategory::Opaque);
    }
    (SymbolScope::Global, SourceCategory::Opaque)
}

fn scoped_path_category(tail: &str) -> Option<SourceCategory> {
    if let Some(node_path) = tail.strip_prefix("nodes/") {
        if node_path.ends_with(".xml") {
            return Some(SourceCategory::GenerationNode);
        }
        return None;
    }
    if let Some(output) = tail.strip_prefix("results/") {
        if output.contains('/') {
            return None;
        }
        if output.ends_with(".json") {
            return Some(SourceCategory::MediaOutput);
        }
        if output.ends_with(".md") {
            return Some(SourceCategory::TextOutput);
        }
    }
    None
}

pub fn classify_project_path(path: &str) -> (SymbolScope, SourceCategory) {
    classify_path(path)
}

fn source_category(path: &str) -> SourceCategory {
    classify_path(path).1
}

pub fn parse_source(file: SourceFile, markdown: Option<MarkdownSourceView>) -> FileDelta {
    parse_source_with_scope(file, markdown, None)
}

pub fn parse_source_in_scope(
    file: SourceFile,
    markdown: Option<MarkdownSourceView>,
    scope: SymbolScope,
) -> FileDelta {
    parse_source_with_scope(file, markdown, Some(scope))
}

fn parse_source_with_scope(
    file: SourceFile,
    markdown: Option<MarkdownSourceView>,
    scope_override: Option<SymbolScope>,
) -> FileDelta {
    let path = file.path.clone();
    let revision = file.revision.clone();
    let Ok(decoded) = std::str::from_utf8(&file.bytes) else {
        let code = match source_category(&path) {
            SourceCategory::Entity | SourceCategory::GenerationNode => DiagnosticCode::INVALID_XML,
            SourceCategory::Document | SourceCategory::TextOutput => {
                DiagnosticCode::INVALID_MARKDOWN
            }
            SourceCategory::MediaOutput | SourceCategory::Manifest | SourceCategory::Opaque => {
                DiagnosticCode::INVALID_VALUE
            }
        };
        let diagnostic =
            Diagnostic::new(code, Severity::Error, 0..file.bytes.len(), revision.clone())
                .with_field("utf8");
        return FileDelta::invalid(path, revision, vec![diagnostic]);
    };
    let text: Arc<str> = Arc::from(decoded);
    let (classified_scope, category) = classify_path(&path);
    let scope = scope_override.unwrap_or(classified_scope);
    let source = match category {
        SourceCategory::Entity => parse_entity_source(&path, &revision, &text),
        SourceCategory::GenerationNode => parse_node_source(&path, &revision, &text, &scope),
        SourceCategory::Document => parse_document_source(&path, &revision, &text, markdown),
        SourceCategory::MediaOutput => parse_media_output_source(&path, &revision, &text),
        SourceCategory::TextOutput => parse_text_output_source(&path, &revision, &text),
        SourceCategory::Manifest => parse_manifest_source(&path, &revision, &text),
        SourceCategory::Opaque => Ok(ParsedSource::new(text)),
    };
    match source {
        Ok(mut source) => {
            source.scope = scope;
            FileDelta::valid(path, revision, source)
        }
        Err(diagnostics) => FileDelta::invalid(path, revision, diagnostics),
    }
}

pub(crate) fn file_scope(snapshot: &SemanticSnapshot, path: &str) -> SymbolScope {
    if let Some(addresses) = snapshot.rows_by_file.get(path)
        && let Some(row) = addresses
            .iter()
            .filter_map(|address| snapshot.rows.get(address))
            .find(|row| row.members.is_empty())
            .or_else(|| {
                addresses
                    .iter()
                    .filter_map(|address| snapshot.rows.get(address))
                    .next()
            })
    {
        return row.scope.clone();
    }
    if let Some(key) = snapshot.output_files.get(path) {
        return key.scope().clone();
    }
    SymbolScope::Global
}

fn strip_bom(text: &str) -> (&str, usize) {
    match text.strip_prefix('\u{feff}') {
        Some(stripped) => (stripped, text.len() - stripped.len()),
        None => (text, 0),
    }
}

fn shift_range(range: Range<usize>, offset: usize) -> Range<usize> {
    range.start.saturating_add(offset)..range.end.saturating_add(offset)
}

fn row(
    scope: SymbolScope,
    address: String,
    root: SymbolId,
    members: Vec<SymbolId>,
    category: SymbolCategory,
) -> SymbolRow {
    SymbolRow {
        address,
        scope,
        root,
        members,
        category,
        display_name: String::new(),
        aliases: Vec::new(),
        file: String::new(),
        revision: String::new(),
        definition: 0..0,
        search: SearchForms::default(),
        details: SymbolDetails::default(),
    }
}

fn row_with_details(
    row: &mut SymbolRow,
    path: &str,
    revision: &str,
    display_name: String,
    aliases: Vec<String>,
    definition: Range<usize>,
    details: SymbolDetails,
) {
    row.file = path.to_owned();
    row.revision = revision.to_owned();
    row.display_name = display_name.clone();
    row.aliases = aliases.clone();
    row.definition = definition;
    let own_id = row.members.last().unwrap_or(&row.root);
    row.search = SearchForms::from_symbol(
        &display_name,
        &aliases,
        own_id,
        details.summary.as_deref(),
        details.description.as_deref(),
    );
    row.details = details;
}

fn attribute_range(node: &Node<'_, '_>, name: &str, offset: usize) -> Option<Range<usize>> {
    node.attribute_node(name)
        .map(|attribute| shift_range(attribute.range_value(), offset))
}

fn child_elements<'a, 'input>(node: Node<'a, 'input>, name: &'static str) -> Vec<Node<'a, 'input>> {
    node.children()
        .filter(|child| child.is_element() && child.tag_name().name() == name)
        .collect()
}

fn text_ranges(node: &Node<'_, '_>, offset: usize) -> Vec<Range<usize>> {
    node.children()
        .filter(|child| child.is_text())
        .map(|child| shift_range(child.range(), offset))
        .collect()
}

fn collect_references(
    text: &str,
    ranges: &[Range<usize>],
    origin: UsageOrigin,
    revision: &str,
    usage_segments_limit: &mut usize,
    usages: &mut Vec<RawUsage>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for reference in syntax::scan_references(text, ranges) {
        if *usage_segments_limit == 0 {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::LIMIT_EXCEEDED,
                    Severity::Error,
                    reference.span(),
                    revision.to_owned(),
                )
                .with_field("references")
                .with_expected(format!("at most {MAX_REFERENCE_COUNT} references")),
            );
            break;
        }
        if let Some(error) = reference.error() {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::new(error.code().code()),
                Severity::Error,
                reference.span(),
                revision.to_owned(),
            ));
            continue;
        }
        let Some(target) = target_from_reference(&reference) else {
            continue;
        };
        *usage_segments_limit -= 1;
        usages.push(RawUsage {
            target,
            range: reference.span(),
            segments: segments_from_reference(&reference),
            origin,
            role: None,
        });
    }
}

fn target_from_reference(reference: &syntax::Reference<'_>) -> Option<Target> {
    let address = reference.address()?;
    let mut target = match address {
        Address::Symbol(symbol) => {
            let root = SymbolId::parse(symbol.root().text()).ok()?;
            let members = symbol
                .members()
                .iter()
                .map(|member| SymbolId::parse(member.text()).ok())
                .collect::<Option<Vec<_>>>()?;
            Target::symbol(root, members)
        }
        Address::Media(media) => Target::media(media.decoded_path()),
    };
    if let Some(selector) = reference.selector() {
        target = target.with_selector(selector.value());
    }
    Some(target)
}

fn segments_from_reference(reference: &syntax::Reference<'_>) -> UsageSegments {
    let Some(address) = reference.address() else {
        return UsageSegments::default();
    };
    let (root, members) = match address {
        Address::Symbol(symbol) => (
            symbol.root().span(),
            symbol
                .members()
                .iter()
                .map(|member| member.span())
                .collect::<Vec<_>>(),
        ),
        Address::Media(media) => (media.path_span(), Vec::new()),
    };
    UsageSegments {
        root,
        members,
        selector: reference.selector().map(|selector| selector.span()),
    }
}

fn shift_segments(mut segments: UsageSegments, offset: usize) -> UsageSegments {
    segments.root = shift_range(segments.root, offset);
    segments.members = segments
        .members
        .into_iter()
        .map(|range| shift_range(range, offset))
        .collect();
    segments.selector = segments.selector.map(|range| shift_range(range, offset));
    segments
}

fn media_type_of(source: &str) -> MediaType {
    MediaType::from_path(source)
}

fn confirmed_media_type(snapshot: &SemanticSnapshot, path: &str, declared: MediaType) -> MediaType {
    snapshot
        .facts
        .get(path)
        .and_then(|entry| entry.media_type())
        .unwrap_or(declared)
}

fn entity_definition(nodes: &[Node<'_, '_>], index: usize, offset: usize) -> Range<usize> {
    nodes
        .get(index)
        .and_then(|node| attribute_range(node, "id", offset))
        .unwrap_or_default()
}

fn parse_entity_source(
    path: &str,
    revision: &str,
    text: &Arc<str>,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let parsed = schema::parse_entity(text, revision);
    let diagnostics = parsed.diagnostics().to_vec();
    let Some(entity) = parsed.value() else {
        return Err(diagnostics);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    source.diagnostics = diagnostics;
    let (parse_text, offset) = strip_bom(text);
    let document = Document::parse(parse_text).ok();
    let root_node = document.as_ref().map(Document::root_element);
    let variant_nodes = root_node.map_or_else(Vec::new, |node| child_elements(node, "variant"));
    let summary_ranges = root_node
        .map(|node| child_elements(node, "summary"))
        .and_then(|nodes| nodes.first().copied())
        .map(|node| text_ranges(&node, offset))
        .unwrap_or_default();
    let root_definition = root_node
        .and_then(|node| attribute_range(&node, "id", offset))
        .unwrap_or_default();
    let base_variant = entity.base_variant();
    let base_media = base_variant.and_then(|variant| variant.primary_media());
    let entity_details = SymbolDetails {
        summary: entity.summary().map(str::to_owned),
        description: base_variant.map(|variant| variant.description().to_owned()),
        anchor_en: base_variant
            .and_then(|variant| variant.english_anchor())
            .map(str::to_owned),
        media_source: base_media.map(|media| media.source().to_owned()),
        media_type: base_media.map(|media| media_type_of(media.source())),
        entity_kind: Some(entity.kind()),
        ..SymbolDetails::default()
    };
    let mut root = row(
        SymbolScope::Global,
        entity.id().as_str().to_owned(),
        entity.id().clone(),
        Vec::new(),
        SymbolCategory::Entity,
    );
    row_with_details(
        &mut root,
        path,
        revision,
        entity.name().to_owned(),
        entity.aliases().to_vec(),
        root_definition,
        entity_details,
    );
    source.rows.push(root);

    for (variant_index, variant) in entity.variants().iter().enumerate() {
        let variant_address = format!("{}/{}", entity.id(), variant.id());
        let variant_definition = entity_definition(&variant_nodes, variant_index, offset);
        let variant_node = variant_nodes.get(variant_index).copied();
        let media_nodes = variant_node.map_or_else(Vec::new, |node| child_elements(node, "media"));
        let variant_media = variant.primary_media();
        let variant_details = SymbolDetails {
            description: Some(variant.description().to_owned()),
            anchor_en: variant.english_anchor().map(str::to_owned),
            media_source: variant_media.map(|media| media.source().to_owned()),
            media_type: variant_media.map(|media| media_type_of(media.source())),
            entity_kind: Some(entity.kind()),
            ..SymbolDetails::default()
        };
        let mut variant_row = row(
            SymbolScope::Global,
            variant_address.clone(),
            entity.id().clone(),
            vec![variant.id().clone()],
            SymbolCategory::Variant,
        );
        row_with_details(
            &mut variant_row,
            path,
            revision,
            variant.name().to_owned(),
            variant.aliases().to_vec(),
            variant_definition,
            variant_details,
        );
        source.rows.push(variant_row);
        for (media_index, media) in variant.media().iter().enumerate() {
            let media_address = format!("{variant_address}/{}", media.id());
            let definition = entity_definition(&media_nodes, media_index, offset);
            let details = SymbolDetails {
                media_source: Some(media.source().to_owned()),
                media_type: Some(media_type_of(media.source())),
                entity_kind: Some(entity.kind()),
                ..SymbolDetails::default()
            };
            let mut media_row = row(
                SymbolScope::Global,
                media_address,
                entity.id().clone(),
                vec![variant.id().clone(), media.id().clone()],
                SymbolCategory::Media,
            );
            row_with_details(
                &mut media_row,
                path,
                revision,
                media
                    .name()
                    .unwrap_or_else(|| media.id().as_str())
                    .to_owned(),
                media.aliases().to_vec(),
                definition,
                details,
            );
            source.rows.push(media_row);
        }
    }
    let mut budget = MAX_REFERENCE_COUNT;
    let description_ranges = variant_nodes
        .iter()
        .flat_map(|node| node.children())
        .filter(|child| matches!(child.tag_name().name(), "desc" | "anchor"))
        .flat_map(|node| text_ranges(&node, offset))
        .collect::<Vec<_>>();
    collect_references(
        text,
        &description_ranges,
        UsageOrigin::EntityDescription,
        revision,
        &mut budget,
        &mut source.usages,
        &mut source.diagnostics,
    );
    if !summary_ranges.is_empty() {
        collect_references(
            text,
            &summary_ranges,
            UsageOrigin::EntitySummary,
            revision,
            &mut budget,
            &mut source.usages,
            &mut source.diagnostics,
        );
    }
    Ok(source)
}
fn parse_node_source(
    path: &str,
    revision: &str,
    text: &Arc<str>,
    scope: &SymbolScope,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let parsed = schema::parse_generation_node(text, revision);
    let diagnostics = parsed.diagnostics().to_vec();
    let Some(node) = parsed.value() else {
        return Err(diagnostics);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    source.diagnostics = diagnostics;
    let (parse_text, offset) = strip_bom(text);
    let document = Document::parse(parse_text).ok();
    let root_node = document.as_ref().map(Document::root_element);
    let root_definition = root_node
        .and_then(|node| attribute_range(&node, "id", offset))
        .unwrap_or_default();
    let prompt_nodes = root_node.map_or_else(Vec::new, |node| child_elements(node, "prompt"));
    let prompt_ranges = prompt_nodes
        .first()
        .map(|node| text_ranges(node, offset))
        .unwrap_or_default();
    let marker_groups = root_node.map_or_else(Vec::new, |node| child_elements(node, "markers"));
    let marker_items = marker_groups
        .first()
        .map_or_else(Vec::new, |node| child_elements(*node, "marker"));
    let input_groups = root_node.map_or_else(Vec::new, |node| child_elements(node, "inputs"));
    let input_items = input_groups
        .first()
        .map_or_else(Vec::new, |node| child_elements(*node, "ref"));
    let details = SymbolDetails {
        prompt: Some(node.prompt().to_owned()),
        prompt_ranges: prompt_ranges.clone(),
        params: Some(node.params().clone()),
        generation_kind: Some(node.kind()),
        locked: node.locked(),
        ..SymbolDetails::default()
    };
    let mut root = row(
        scope.clone(),
        node.id().as_str().to_owned(),
        node.id().clone(),
        Vec::new(),
        SymbolCategory::GenerationNode,
    );
    row_with_details(
        &mut root,
        path,
        revision,
        node.name().to_owned(),
        node.aliases().to_vec(),
        root_definition,
        details,
    );
    source.rows.push(root);
    for (index, marker) in node.markers().iter().enumerate() {
        let definition = marker_items
            .get(index)
            .and_then(|node| attribute_range(node, "id", offset))
            .unwrap_or_default();
        let details = SymbolDetails {
            marker_time: Some(marker.time().clone()),
            generation_kind: Some(node.kind()),
            ..SymbolDetails::default()
        };
        let mut marker_row = row(
            scope.clone(),
            format!("{}/{}", node.id(), marker.id()),
            node.id().clone(),
            vec![marker.id().clone()],
            SymbolCategory::TimeMarker,
        );
        row_with_details(
            &mut marker_row,
            path,
            revision,
            marker.name().to_owned(),
            marker.aliases().to_vec(),
            definition,
            details,
        );
        source.rows.push(marker_row);
    }
    let mut budget = MAX_REFERENCE_COUNT;
    if let Some(ranges) = source
        .rows
        .first()
        .map(|row| row.details.prompt_ranges.clone())
        .filter(|ranges| !ranges.is_empty())
    {
        collect_references(
            text,
            &ranges,
            UsageOrigin::Prompt,
            revision,
            &mut budget,
            &mut source.usages,
            &mut source.diagnostics,
        );
    }
    for (index, binding) in node.inputs().iter().enumerate() {
        let range = input_items
            .get(index)
            .and_then(|node| attribute_range(node, "target", offset))
            .unwrap_or_default();
        match Target::parse(binding.target()) {
            Ok(target) => {
                let reference = syntax::parse_address(binding.target());
                let segments = if reference.address().is_some() {
                    shift_segments(segments_from_reference(&reference), range.start)
                } else {
                    shift_segments(canonical_segments(&target), range.start)
                };
                source.usages.push(RawUsage {
                    segments,
                    target,
                    range,
                    origin: UsageOrigin::Input,
                    role: Some(binding.role().to_owned()),
                });
            }
            Err(mut diagnostic) => {
                if !range.is_empty() {
                    diagnostic = diagnostic.with_range(range);
                }
                source.diagnostics.push(diagnostic);
            }
        }
    }
    Ok(source)
}

fn parse_document_source(
    path: &str,
    revision: &str,
    text: &Arc<str>,
    markdown: Option<MarkdownSourceView>,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let Some(markdown) = markdown else {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_MARKDOWN,
            Severity::Error,
            0..text.len(),
            revision.to_owned(),
        )
        .with_field("markdown");
        return Err(vec![diagnostic]);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    let Some(front_matter) = markdown.front_matter() else {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_MARKDOWN,
            Severity::Error,
            0..text.len(),
            revision.to_owned(),
        )
        .with_field("front_matter");
        return Err(vec![diagnostic]);
    };
    let (id_field, kind_field, name_field) =
        match (front_matter.id(), front_matter.kind(), front_matter.name()) {
            (Some(id), Some(kind), Some(name)) => (id, kind, name),
            _ => {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::INVALID_MARKDOWN,
                    Severity::Error,
                    0..text.len(),
                    revision.to_owned(),
                )
                .with_field("front_matter");
                return Err(vec![diagnostic]);
            }
        };
    let id = match SymbolId::parse(id_field.text()) {
        Ok(id) => id,
        Err(mut diagnostic) => {
            diagnostic = diagnostic.with_range(id_field.range().clone());
            return Err(vec![diagnostic]);
        }
    };
    if id.is_base_variant() {
        return Err(vec![
            Diagnostic::new(
                DiagnosticCode::INVALID_SCHEMA,
                Severity::Error,
                id_field.range().clone(),
                revision.to_owned(),
            )
            .with_field("id")
            .with_expected("a non-reserved document id"),
        ]);
    }
    if !matches!(
        kind_field.text(),
        "script" | "storyboard" | "lore" | "notes" | "source"
    ) {
        source.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_MARKDOWN,
                Severity::Error,
                kind_field.range().clone(),
                revision.to_owned(),
            )
            .with_field("kind")
            .with_expected("script, storyboard, lore, notes or source"),
        );
    }
    let aliases = front_matter
        .aliases()
        .iter()
        .map(|alias| alias.text().to_owned())
        .collect::<Vec<_>>();
    let body_start = markdown
        .scannable_ranges()
        .first()
        .map(|range| range.start)
        .into_iter()
        .chain(
            markdown
                .headings()
                .first()
                .map(|heading| heading.range().start),
        )
        .min()
        .unwrap_or(0);
    let details = SymbolDetails {
        summary: front_matter
            .summary()
            .map(|summary| summary.text().to_owned()),
        section_body: Some(body_start..text.len()),
        ..SymbolDetails::default()
    };
    let mut root = row(
        SymbolScope::Global,
        id.as_str().to_owned(),
        id.clone(),
        Vec::new(),
        SymbolCategory::Document,
    );
    row_with_details(
        &mut root,
        path,
        revision,
        name_field.text().to_owned(),
        aliases,
        id_field.range().clone(),
        details,
    );
    source.rows.push(root);
    let mut seen = BTreeMap::<String, Range<usize>>::new();
    let mut anchored_sections = BTreeSet::new();
    for heading in markdown.headings() {
        let section_name = text
            .get(heading.text_range().clone())
            .unwrap_or_default()
            .trim()
            .to_owned();
        let Some(anchor) = heading.anchor() else {
            let position = heading.text_range().end.min(text.len());
            source.headings.push(HeadingCandidate {
                position,
                forms: SearchForms::from_parts(&section_name, &[], ""),
            });
            continue;
        };
        let section_id = match SymbolId::parse(anchor.id()) {
            Ok(section_id) => section_id,
            Err(mut diagnostic) => {
                diagnostic = diagnostic.with_range(anchor.id_range().clone());
                source.diagnostics.push(diagnostic);
                continue;
            }
        };
        if section_id.is_base_variant() {
            source.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_SCHEMA,
                    Severity::Error,
                    anchor.id_range().clone(),
                    revision.to_owned(),
                )
                .with_field("id")
                .with_expected("a non-reserved section id"),
            );
            continue;
        }
        let section_address = format!("{id}/{section_id}");
        anchored_sections.insert(section_id.clone());
        if let Some(previous) = seen.insert(section_address.clone(), anchor.id_range().clone()) {
            source.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::DUPLICATE_ID,
                    Severity::Error,
                    anchor.id_range().clone(),
                    revision.to_owned(),
                )
                .with_related(RelatedLocation::in_file(
                    path.to_owned(),
                    previous,
                    revision.to_owned(),
                )),
            );
            continue;
        }
        let section_aliases = front_matter
            .section_aliases()
            .iter()
            .filter(|(section, _)| section.text() == anchor.id())
            .flat_map(|(_, aliases)| aliases.iter().map(|alias| alias.text().to_owned()))
            .collect::<Vec<_>>();
        let section_end = heading.section_range().end.min(text.len());
        let body_start = heading.range().end.min(text.len());
        let details = SymbolDetails {
            section_body: Some(body_start..section_end),
            ..SymbolDetails::default()
        };
        let mut section = row(
            SymbolScope::Global,
            section_address,
            id.clone(),
            vec![section_id],
            SymbolCategory::Section,
        );
        row_with_details(
            &mut section,
            path,
            revision,
            section_name,
            section_aliases,
            anchor.id_range().clone(),
            details,
        );
        source.rows.push(section);
    }
    for alias in front_matter.aliases() {
        if let Err(violation) = schema::validate_alias_value(alias.text()) {
            source.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_ALIAS,
                    Severity::Error,
                    alias.range().clone(),
                    revision.to_owned(),
                )
                .with_field("aliases")
                .with_expected(violation.expected()),
            );
        }
    }
    if front_matter.aliases().len() > 8 {
        let range = front_matter
            .aliases()
            .first()
            .map(|alias| alias.range().clone())
            .unwrap_or_else(|| id_field.range().clone());
        source.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_ALIAS,
                Severity::Error,
                range,
                revision.to_owned(),
            )
            .with_field("aliases")
            .with_expected("at-most-8-aliases"),
        );
    }
    let alias_values = front_matter
        .aliases()
        .iter()
        .map(|alias| alias.text().to_owned())
        .collect::<Vec<_>>();
    if let Err(schema::AliasViolation::Duplicate) = schema::validate_alias_list(&alias_values) {
        let range = front_matter
            .aliases()
            .last()
            .map(|alias| alias.range().clone())
            .unwrap_or_else(|| id_field.range().clone());
        source.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_ALIAS,
                Severity::Error,
                range,
                revision.to_owned(),
            )
            .with_field("aliases")
            .with_expected("unique-alias"),
        );
    }
    for (section, section_aliases) in front_matter.section_aliases() {
        if !anchored_sections
            .iter()
            .any(|section_id| section_id.as_str() == section.text())
        {
            source.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_MARKDOWN,
                    Severity::Error,
                    section.range().clone(),
                    revision.to_owned(),
                )
                .with_field("section_aliases")
                .with_expected("an explicit heading anchor"),
            );
        }
        let values = section_aliases
            .iter()
            .map(|alias| alias.text().to_owned())
            .collect::<Vec<_>>();
        if let Err(violation) = schema::validate_alias_list(&values) {
            let range = section_aliases
                .first()
                .map(|alias| alias.range().clone())
                .unwrap_or_else(|| section.range().clone());
            source.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_ALIAS,
                    Severity::Error,
                    range,
                    revision.to_owned(),
                )
                .with_field("section_aliases")
                .with_expected(violation.expected()),
            );
        }
    }
    let ranges = markdown.scannable_ranges().to_vec();
    let mut budget = MAX_REFERENCE_COUNT;
    collect_references(
        text,
        &ranges,
        UsageOrigin::DocumentBody,
        revision,
        &mut budget,
        &mut source.usages,
        &mut source.diagnostics,
    );
    Ok(source)
}

fn parse_media_output_source(
    path: &str,
    revision: &str,
    text: &Arc<str>,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let node = path
        .rsplit_once('/')
        .map(|(_, file)| file)
        .and_then(|file| file.strip_suffix(".json"))
        .unwrap_or_default();
    let parsed = schema::parse_media_output(text, node, revision);
    let diagnostics = parsed.diagnostics().to_vec();
    let Some(output) = parsed.value() else {
        return Err(diagnostics);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    source.diagnostics = diagnostics;
    source.media_outputs.push((
        output.node().clone(),
        output.source().to_owned(),
        path.to_owned(),
    ));
    Ok(source)
}

fn parse_text_output_source(
    path: &str,
    revision: &str,
    text: &Arc<str>,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let node = path
        .rsplit_once('/')
        .map(|(_, file)| file)
        .and_then(|file| file.strip_suffix(".md"))
        .unwrap_or_default();
    let parsed = schema::parse_text_output(text, node, revision);
    let diagnostics = parsed.diagnostics().to_vec();
    let Some(output) = parsed.value() else {
        return Err(diagnostics);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    source.diagnostics = diagnostics;
    source.text_outputs.push(output.clone());
    Ok(source)
}

fn parse_manifest_source(
    _path: &str,
    revision: &str,
    text: &Arc<str>,
) -> Result<ParsedSource, Vec<Diagnostic>> {
    let parsed = manifest::parse_manifest(text, revision);
    let diagnostics = parsed.diagnostics().to_vec();
    let Some(manifest) = parsed.value() else {
        return Err(diagnostics);
    };
    let mut source = ParsedSource::new(Arc::clone(text));
    source.diagnostics = diagnostics;
    source.manifest = Some(manifest.clone());
    Ok(source)
}

pub(crate) struct ResolutionFailure {
    code: ReferenceDiagnosticCode,
    segment: FailureSegment,
    related: Vec<RelatedLocation>,
    expected: Option<String>,
    field: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureSegment {
    Root,
    Member(usize),
    Selector,
}

impl ResolutionFailure {
    fn new(code: ReferenceDiagnosticCode, segment: FailureSegment) -> Self {
        Self {
            code,
            segment,
            related: Vec::new(),
            expected: None,
            field: None,
        }
    }

    fn with_related(mut self, related: RelatedLocation) -> Self {
        self.related.push(related);
        self
    }

    fn with_expected(mut self, expected: impl Into<String>) -> Self {
        self.expected = Some(expected.into());
        self
    }

    fn diagnostic(&self, revision: &str, segments: &UsageSegments) -> Diagnostic {
        let range = match self.segment {
            FailureSegment::Root => segments.root.clone(),
            FailureSegment::Member(index) => segments
                .members
                .get(index)
                .cloned()
                .unwrap_or_else(|| zero_width(segments.root.end)),
            FailureSegment::Selector => segments
                .selector
                .clone()
                .unwrap_or_else(|| zero_width(segments.root.end)),
        };
        let mut diagnostic = Diagnostic::new(
            DiagnosticCode::new(self.code.code()),
            Severity::Error,
            range,
            revision,
        );
        if let Some(field) = &self.field {
            diagnostic = diagnostic.with_field(field.clone());
        }
        if let Some(expected) = &self.expected {
            diagnostic = diagnostic.with_expected(expected.clone());
        }
        for related in &self.related {
            diagnostic = diagnostic.with_related(related.clone());
        }
        diagnostic
    }
}

fn zero_width(position: usize) -> Range<usize> {
    position..position
}

fn canonical_segments(target: &Target) -> UsageSegments {
    let mut cursor = 0usize;
    let root_text = target.root().map(SymbolId::as_str).unwrap_or_default();
    let root = cursor..cursor + root_text.len();
    cursor = root.end;
    let mut members = Vec::new();
    for member in target.members() {
        cursor += 1;
        let start = cursor;
        cursor += member.as_str().len();
        members.push(start..cursor);
    }
    let selector = target.selector().map(|selector| {
        let text = crate::contracts::selector_text(selector);
        cursor += 1;
        cursor..cursor + text.len()
    });
    UsageSegments {
        root,
        members,
        selector,
    }
}

fn install_row(snapshot: &mut SemanticSnapshot, symbol_row: SymbolRow) {
    let address = symbol_row.row_key();
    if let Some(existing) = snapshot.rows.get(&address).cloned()
        && existing.file != symbol_row.file
        && let Some(entries) = snapshot.duplicate_rows.entry_or_default(address.clone())
    {
        if !entries
            .iter()
            .any(|entry| entry.file == existing.file && entry.definition == existing.definition)
        {
            entries.push(existing);
        }
        if !entries
            .iter()
            .any(|entry| entry.file == symbol_row.file && entry.definition == symbol_row.definition)
        {
            entries.push(symbol_row.clone());
        }
    }
    snapshot.rows.insert(address, symbol_row);
}

fn install_root_row(snapshot: &mut SemanticSnapshot, key: &NodeKey, address: &str) {
    if let Some(addresses) = snapshot.root_rows.entry_or_default(key.clone()) {
        addresses.push(address.to_owned());
    }
    refresh_duplicate_root(snapshot, key);
}

fn remove_root_row(snapshot: &mut SemanticSnapshot, address: &str) {
    let Some(row) = snapshot.rows.get(address) else {
        return;
    };
    if !row.members.is_empty() {
        return;
    }
    let key = row.node_key();
    let mut remaining = 0usize;
    if let Some(addresses) = snapshot.root_rows.get_mut(&key) {
        if let Some(position) = addresses.iter().position(|entry| entry == address) {
            addresses.remove(position);
        }
        remaining = addresses.len();
    }
    if remaining == 0 {
        snapshot.root_rows.remove(&key);
        snapshot.duplicate_roots.remove(&key);
    } else {
        refresh_duplicate_root(snapshot, &key);
    }
}

fn refresh_duplicate_root(snapshot: &mut SemanticSnapshot, key: &NodeKey) {
    let duplicate = snapshot
        .root_rows
        .get(key)
        .is_some_and(|addresses| addresses.len() > 1);
    if duplicate {
        let addresses = snapshot.root_rows.get(key).cloned().unwrap_or_default();
        snapshot.duplicate_roots.insert(key.clone(), addresses);
    } else {
        snapshot.duplicate_roots.remove(key);
    }
}

fn remove_row(snapshot: &mut SemanticSnapshot, address: &str, path: &str) {
    let Some(entries) = snapshot.duplicate_rows.get_mut(address) else {
        if snapshot
            .rows
            .get(address)
            .is_some_and(|row| row.file == path)
        {
            snapshot.rows.remove(address);
        }
        return;
    };
    entries.retain(|entry| entry.file != path);
    let survivor = entries.first().cloned();
    let remaining = entries.len();
    if remaining == 0 {
        snapshot.duplicate_rows.remove(address);
        snapshot.rows.remove(address);
    } else {
        if remaining == 1 {
            snapshot.duplicate_rows.remove(address);
        }
        if let Some(survivor) = survivor {
            snapshot.rows.insert(address.to_owned(), survivor);
        }
    }
}

fn apply_delta(
    snapshot: &mut SemanticSnapshot,
    delta: FileDelta,
    impacted: &mut BTreeSet<NodeKey>,
    changed_roots: &mut BTreeSet<NodeKey>,
) {
    let path = delta.path.clone();
    let old_roots = roots_of_file(snapshot, &path);
    impacted.extend(old_roots.iter().cloned());
    if let Some(owner) = snapshot.output_files.get(&path) {
        impacted.insert(owner.clone());
    }
    let new_roots = match &delta.content {
        crate::contracts::DeltaContent::Valid(source) => source
            .rows
            .iter()
            .filter(|row| row.members.is_empty())
            .map(SymbolRow::node_key)
            .collect::<BTreeSet<_>>(),
        crate::contracts::DeltaContent::Invalid(_) | crate::contracts::DeltaContent::Removed => {
            BTreeSet::new()
        }
    };
    let mut candidates = old_roots.into_iter().collect::<BTreeSet<_>>();
    candidates.extend(new_roots);
    let before = candidates
        .into_iter()
        .map(|key| {
            let existed = snapshot.root_rows.contains_key(&key);
            (key, existed)
        })
        .collect::<Vec<_>>();
    match delta.content {
        crate::contracts::DeltaContent::Removed => {
            remove_file(snapshot, &path);
        }
        crate::contracts::DeltaContent::Invalid(diagnostics) => {
            let previous = snapshot.files.get(&path).cloned();
            snapshot.files.insert(
                path.clone(),
                StoredFile {
                    revision: delta.revision.clone(),
                    text: previous
                        .map(|file| file.text)
                        .unwrap_or_else(|| Arc::from("")),
                    valid: false,
                    parse_diagnostics: diagnostics,
                },
            );
        }
        crate::contracts::DeltaContent::Valid(source) => {
            remove_file(snapshot, &path);
            if let Some(manifest) = &source.manifest {
                snapshot.defaults = manifest.creative_defaults().clone();
            }
            snapshot.files.insert(
                path.clone(),
                StoredFile {
                    revision: delta.revision.clone(),
                    text: Arc::clone(&source.text),
                    valid: true,
                    parse_diagnostics: source.diagnostics.clone(),
                },
            );
            let mut addresses = Vec::with_capacity(source.rows.len());
            for symbol_row in &source.rows {
                impacted.insert(symbol_row.node_key());
                let address = symbol_row.row_key();
                addresses.push(address.clone());
                let root_key = symbol_row.node_key();
                let root_row = symbol_row.members.is_empty();
                install_row(snapshot, symbol_row.clone());
                if root_row {
                    install_root_row(snapshot, &root_key, &address);
                }
            }
            for symbol_row in &source.rows {
                attach_child(snapshot, &symbol_row.scope, &symbol_row.address);
            }
            snapshot.rows_by_file.insert(path.clone(), addresses);
            snapshot
                .raw_usages
                .insert(path.clone(), source.usages.clone());
            snapshot
                .heading_candidates
                .insert(path.clone(), source.headings.clone());
            for (node, source_path, output_path) in &source.media_outputs {
                let key = NodeKey::new(source.scope.clone(), node.clone());
                impacted.insert(key.clone());
                snapshot
                    .media_outputs
                    .insert(key.clone(), source_path.clone());
                snapshot
                    .media_outputs_by_file
                    .insert(output_path.clone(), (key.clone(), source_path.clone()));
                snapshot.output_files.insert(output_path.clone(), key);
            }
            for output in &source.text_outputs {
                let key = NodeKey::new(source.scope.clone(), output.node().clone());
                impacted.insert(key.clone());
                snapshot.text_outputs.insert(key.clone(), output.clone());
                snapshot
                    .text_outputs_by_file
                    .insert(path.clone(), (key.clone(), output.clone()));
                snapshot.output_files.insert(path.clone(), key);
            }
        }
    }
    for (key, existed) in before {
        if existed != snapshot.root_rows.contains_key(&key) {
            changed_roots.insert(key);
        }
    }
}

fn roots_of_file(snapshot: &SemanticSnapshot, path: &str) -> Vec<NodeKey> {
    snapshot
        .rows_by_file
        .get(path)
        .map(|addresses| {
            addresses
                .iter()
                .filter_map(|address| snapshot.rows.get(address))
                .filter(|row| row.members.is_empty())
                .map(SymbolRow::node_key)
                .collect()
        })
        .unwrap_or_default()
}

fn attach_child(snapshot: &mut SemanticSnapshot, scope: &SymbolScope, address: &str) {
    let Some((parent, _)) = address.rsplit_once('/') else {
        return;
    };
    if let Some(children) = snapshot
        .children
        .entry_or_default(scope.qualified_address(parent))
    {
        if !children.iter().any(|child| child == address) {
            children.push(address.to_owned());
        }
    }
}

fn detach_child(snapshot: &mut SemanticSnapshot, scope: &SymbolScope, address: &str) {
    let Some((parent, _)) = address.rsplit_once('/') else {
        return;
    };
    let parent_key = scope.qualified_address(parent);
    let mut remove_parent = false;
    if let Some(children) = snapshot.children.get_mut(&parent_key) {
        children.retain(|child| child != address);
        remove_parent = children.is_empty();
    }
    if remove_parent {
        snapshot.children.remove(&parent_key);
    }
}

fn remove_file(snapshot: &mut SemanticSnapshot, path: &str) {
    if let Some(addresses) = snapshot.rows_by_file.remove(path) {
        for address in &addresses {
            let row_info = snapshot
                .rows
                .get(address)
                .map(|row| (row.scope.clone(), row.address.clone()));
            remove_root_row(snapshot, address);
            remove_row(snapshot, address, path);
            if let Some((scope, local_address)) = row_info
                && !snapshot.rows.contains_key(address)
            {
                detach_child(snapshot, &scope, &local_address);
            }
        }
    }
    if let Some(usages) = snapshot.file_usages.remove(path) {
        remove_usage_index(snapshot, path, &usages);
    }
    remove_unresolved_index(snapshot, path);
    snapshot.raw_usages.remove(path);
    snapshot.heading_candidates.remove(path);
    snapshot.reference_diagnostics.remove(path);
    snapshot.diagnostics.remove(path);
    snapshot.files.remove(path);
    if let Some(node) = snapshot.output_files.remove(path) {
        if path.ends_with(".json") {
            snapshot.media_outputs_by_file.remove(path);
            let survivor = snapshot
                .media_outputs_by_file
                .iter()
                .filter(|(_, (entry_node, _))| entry_node == &node)
                .min_by(|(left, _), (right, _)| left.cmp(right))
                .map(|(_, (_, source_path))| source_path.clone());
            if let Some(source_path) = survivor {
                snapshot.media_outputs.insert(node, source_path);
            } else {
                snapshot.media_outputs.remove(&node);
            }
        } else {
            snapshot.text_outputs_by_file.remove(path);
            let survivor = snapshot
                .text_outputs_by_file
                .iter()
                .filter(|(_, (entry_node, _))| entry_node == &node)
                .min_by(|(left, _), (right, _)| left.cmp(right))
                .map(|(_, (_, output))| output.clone());
            if let Some(output) = survivor {
                snapshot.text_outputs.insert(node, output);
            } else {
                snapshot.text_outputs.remove(&node);
            }
        }
    }
}

fn remove_usage_index(snapshot: &mut SemanticSnapshot, path: &str, usages: &[Usage]) {
    for usage in usages {
        let key = usage_key(usage);
        if let Some(entries) = snapshot.usages_by_target.get_mut(&key) {
            entries.retain(|entry| {
                !(entry.path == path && entry.range == usage.range && entry.target == usage.target)
            });
            if entries.is_empty() {
                snapshot.usages_by_target.remove(&key);
            }
        }
    }
}

fn remove_unresolved_index(snapshot: &mut SemanticSnapshot, path: &str) {
    let Some(keys) = snapshot.unresolved_targets_by_file.remove(path) else {
        return;
    };
    for key in keys {
        if let Some(files) = snapshot.unresolved_files_by_target.get_mut(&key) {
            files.retain(|entry| entry != path);
            if files.is_empty() {
                snapshot.unresolved_files_by_target.remove(&key);
            }
        }
    }
}

fn usage_key(usage: &Usage) -> String {
    usage.target_key()
}

fn graph_signature(snapshot: &SemanticSnapshot) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (path, usages) in &snapshot.raw_usages {
        let source_scope = file_scope(snapshot, path);
        mix(path.as_bytes());
        if let Some(owner) = snapshot.rows_by_file.get(path).and_then(|addresses| {
            addresses
                .iter()
                .filter_map(|address| snapshot.rows.get(address))
                .find(|row| row.members.is_empty())
        }) {
            mix(&[2]);
            mix(owner.scope.to_string().as_bytes());
            mix(owner.root.as_str().as_bytes());
            mix(&[3]);
            mix(owner.category.as_str().as_bytes());
        }
        mix(&[4]);
        for usage in usages {
            mix(usage.target.as_str().as_bytes());
            mix(&[7, u8::from(usage.role.as_deref() == Some("sequence"))]);
            if let Some(root) = usage.target.root()
                && let Some(target_row) = root_row_in_allowed_scope(snapshot, &source_scope, root)
            {
                mix(&[5]);
                mix(target_row.file.as_bytes());
                mix(&[6]);
                mix(target_row.category.as_str().as_bytes());
                mix(&[9]);
                mix(target_row.scope.to_string().as_bytes());
            }
            mix(&[0]);
        }
        mix(&[1]);
    }
    hash
}

fn root_row_in_allowed_scope<'a>(
    snapshot: &'a SemanticSnapshot,
    source_scope: &SymbolScope,
    root: &SymbolId,
) -> Option<&'a SymbolRow> {
    if !source_scope.is_global()
        && let Some(row) =
            snapshot.row_by_key(&NodeKey::new(source_scope.clone(), root.clone()))
    {
        return Some(row);
    }
    snapshot.row_by_key(&NodeKey::global(root.clone()))
}

pub fn update_snapshot(
    previous: Option<&SemanticSnapshot>,
    update: SemanticUpdate,
) -> SemanticSnapshot {
    let SemanticUpdate {
        files,
        directories: _,
        facts,
        defaults,
    } = update;
    let mut snapshot = previous.cloned().unwrap_or_default();
    snapshot.version = snapshot.version.saturating_add(1);
    if let Some(defaults) = defaults {
        snapshot.defaults = defaults;
    }
    let mut impacted = BTreeSet::new();
    let mut changed_roots = BTreeSet::new();
    let mut changed_paths = Vec::new();
    let fact_paths = facts
        .iter()
        .map(|result| media_address(&result.path))
        .collect::<Vec<_>>();
    for delta in files {
        changed_paths.push(delta.path.clone());
        apply_delta(&mut snapshot, delta, &mut impacted, &mut changed_roots);
    }
    if !facts.is_empty() {
        let mut raw_fact_paths = BTreeSet::new();
        let entries = Arc::make_mut(&mut snapshot.facts);
        for result in facts {
            raw_fact_paths.insert(result.path.clone());
            entries.insert(result.path, result.entry);
        }
        for row in snapshot.symbols() {
            if row
                .media_source()
                .is_some_and(|source| raw_fact_paths.contains(source))
            {
                impacted.insert(row.node_key());
            }
        }
        for (node, output_path) in &snapshot.media_outputs {
            if raw_fact_paths.contains(output_path) {
                impacted.insert(node.clone());
            }
        }
    }
    let mut affected: BTreeSet<String> = changed_paths.into_iter().collect();
    for key in &impacted {
        let root_text = key.qualified_address();
        let prefix = format!("{root_text}/");
        for (address, usages) in &snapshot.usages_by_target {
            if address == &root_text || address.starts_with(&prefix) {
                for usage in usages {
                    affected.insert(usage.path.clone());
                }
            }
        }
        let bare = key.id().as_str();
        let bare_prefix = format!("{bare}/");
        for (address, files) in &snapshot.unresolved_files_by_target {
            if address == bare || address.starts_with(&bare_prefix) {
                for file in files {
                    affected.insert(file.clone());
                }
            }
        }
    }
    if !changed_roots.is_empty() {
        let changed_ids = changed_roots
            .iter()
            .map(NodeKey::id)
            .collect::<BTreeSet<_>>();
        for (path, usages) in &snapshot.raw_usages {
            if usages.iter().any(|usage| {
                usage
                    .target
                    .root()
                    .is_some_and(|root| changed_ids.contains(root))
            }) {
                affected.insert(path.clone());
            }
        }
    }
    for path in &fact_paths {
        if let Some(usages) = snapshot.usages_by_target.get(path) {
            for usage in usages {
                affected.insert(usage.path.clone());
            }
        }
        if let Some(files) = snapshot.unresolved_files_by_target.get(path) {
            for file in files {
                affected.insert(file.clone());
            }
        }
    }
    let affected_paths = affected
        .into_iter()
        .filter(|path| snapshot.files.contains_key(path))
        .collect::<Vec<_>>();
    for path in &affected_paths {
        resolve_file_usages(&mut snapshot, path);
    }
    let previous_cross_paths = snapshot
        .cross_diagnostics
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    rebuild_cross_diagnostics(&mut snapshot);
    let signature = graph_signature(&snapshot);
    if snapshot.graph_signature != Some(signature) {
        snapshot.graph_signature = Some(signature);
        rebuild_graph(&mut snapshot);
        rebuild_cycles(&mut snapshot);
    }
    let mut diagnostic_paths = affected_paths;
    diagnostic_paths.extend(previous_cross_paths);
    diagnostic_paths.extend(snapshot.cross_diagnostics.keys().cloned());
    diagnostic_paths.sort();
    diagnostic_paths.dedup();
    diagnostic_paths.retain(|path| snapshot.files.contains_key(path));
    for path in diagnostic_paths {
        let mut merged = snapshot
            .files
            .get(&path)
            .map(|file| file.parse_diagnostics.clone())
            .unwrap_or_default();
        if let Some(entries) = snapshot.reference_diagnostics.get(&path) {
            merged.extend(entries.iter().cloned());
        }
        if let Some(entries) = snapshot.cross_diagnostics.get(&path) {
            merged.extend(entries.iter().cloned());
        }
        merged.sort_by(|left, right| {
            left.range()
                .start
                .cmp(&right.range().start)
                .then_with(|| left.range().end.cmp(&right.range().end))
        });
        snapshot.diagnostics.insert(path, merged);
    }
    snapshot
}

fn resolve_file_usages(snapshot: &mut SemanticSnapshot, path: &str) {
    let revision = snapshot
        .files
        .get(path)
        .map(|file| file.revision.clone())
        .unwrap_or_default();
    let raw = snapshot.raw_usages.get(path).cloned().unwrap_or_default();
    let source_scope = file_scope(snapshot, path);
    let previous = snapshot.file_usages.remove(path).unwrap_or_default();
    remove_usage_index(snapshot, path, &previous);
    remove_unresolved_index(snapshot, path);
    let mut resolved = Vec::with_capacity(raw.len());
    let mut unresolved_keys = BTreeSet::new();
    let mut diagnostics = Vec::new();
    for raw_usage in raw {
        match resolve_internal_in_scope(snapshot, &source_scope, &raw_usage.target) {
            Ok(target) => {
                let usage = Usage {
                    target: raw_usage.target.clone(),
                    resolved_address: target.address.clone(),
                    scope: target.scope.clone(),
                    path: path.to_owned(),
                    revision: revision.clone(),
                    range: raw_usage.range.clone(),
                    origin: raw_usage.origin,
                    role: raw_usage.role.clone(),
                    segments: raw_usage.segments.clone(),
                };
                if !source_scope.is_global()
                    && target.scope == source_scope
                    && let Some(root) = raw_usage.target.root()
                {
                    let related = shadowed_global_locations(snapshot, &source_scope, root);
                    if !related.is_empty() {
                        let mut diagnostic = Diagnostic::new(
                            DiagnosticCode::new(ReferenceDiagnosticCode::Shadowed.code()),
                            Severity::Warning,
                            raw_usage.segments.root.clone(),
                            revision.clone(),
                        )
                        .with_field("id");
                        for location in related {
                            diagnostic = diagnostic.with_related(location);
                        }
                        diagnostics.push(diagnostic);
                    }
                }
                let key = usage.target_key();
                resolved.push((usage, key));
            }
            Err(failure) => {
                unresolved_keys.insert(raw_usage.target.address_text());
                diagnostics.push(failure.diagnostic(&revision, &raw_usage.segments));
            }
        }
    }
    let mut usages = Vec::with_capacity(resolved.len());
    for (usage, key) in resolved {
        usages.push(usage.clone());
        if let Some(entries) = snapshot.usages_by_target.entry_or_default(key) {
            entries.push(usage);
        }
    }
    if !unresolved_keys.is_empty() {
        let keys = unresolved_keys.into_iter().collect::<Vec<_>>();
        for key in &keys {
            if let Some(files) = snapshot
                .unresolved_files_by_target
                .entry_or_default(key.clone())
                && !files.iter().any(|existing| existing == path)
            {
                files.push(path.to_owned());
            }
        }
        snapshot
            .unresolved_targets_by_file
            .insert(path.to_owned(), keys);
    }
    snapshot.file_usages.insert(path.to_owned(), usages);
    snapshot
        .reference_diagnostics
        .insert(path.to_owned(), diagnostics);
}

fn shadowed_global_locations(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    root: &SymbolId,
) -> Vec<RelatedLocation> {
    if scope.is_global() {
        return Vec::new();
    }
    let local = NodeKey::new(scope.clone(), root.clone());
    if !snapshot.root_rows.contains_key(&local) {
        return Vec::new();
    }
    let global = NodeKey::global(root.clone());
    if !snapshot.root_rows.contains_key(&global) {
        return Vec::new();
    }
    snapshot
        .rows_for_root(&global)
        .into_iter()
        .map(|row| {
            RelatedLocation::in_file(row.file.clone(), row.definition.clone(), row.revision.clone())
        })
        .collect()
}

fn push_cross_diagnostic(snapshot: &mut SemanticSnapshot, path: &str, diagnostic: Diagnostic) {
    if let Some(entries) = snapshot.cross_diagnostics.entry_or_default(path.to_owned()) {
        entries.push(diagnostic);
    }
}

fn rebuild_cross_diagnostics(snapshot: &mut SemanticSnapshot) {
    snapshot.cross_diagnostics.retain(|_, diagnostics| {
        diagnostics.retain(|diagnostic| diagnostic.code() == DiagnosticCode::DEPENDENCY_CYCLE);
        !diagnostics.is_empty()
    });
    snapshot.conflicted_outputs.clear();
    let mut conflicted = BTreeSet::new();
    let mut collected: Vec<(String, Diagnostic)> = Vec::new();
    for key in snapshot.duplicate_roots.keys() {
        let rows = snapshot.rows_for_root(key);
        for (index, row) in rows.iter().enumerate() {
            let mut diagnostic = Diagnostic::new(
                DiagnosticCode::DUPLICATE_ID,
                Severity::Error,
                row.definition.clone(),
                row.revision.clone(),
            )
            .with_field("id")
            .with_expected(key.id().as_str());
            for (other_index, other) in rows.iter().enumerate() {
                if index != other_index {
                    diagnostic = diagnostic.with_related(RelatedLocation::in_file(
                        other.file.clone(),
                        other.definition.clone(),
                        other.revision.clone(),
                    ));
                }
            }
            collected.push((row.file.clone(), diagnostic));
        }
    }
    let mut output_paths = BTreeMap::<NodeKey, Vec<String>>::new();
    for (path, node) in &snapshot.output_files {
        output_paths
            .entry(node.clone())
            .or_default()
            .push(path.clone());
    }
    for (node, paths) in &output_paths {
        if paths.len() <= 1 {
            continue;
        }
        conflicted.insert(node.clone());
        let has_media = snapshot.media_outputs.contains_key(node);
        let has_text = snapshot.text_outputs.contains_key(node);
        if has_media && has_text {
            continue;
        }
        let Some(first) = paths.first() else {
            continue;
        };
        for path in &paths[1..] {
            let diagnostic = Diagnostic::new(
                DiagnosticCode::OUTPUT_OWNER_CONFLICT,
                Severity::Error,
                0..0,
                snapshot
                    .files
                    .get(path)
                    .map(|file| file.revision.clone())
                    .unwrap_or_default(),
            )
            .with_field("node")
            .with_expected("unique-output-owner")
            .with_related(RelatedLocation::in_file(
                first.clone(),
                0..0,
                snapshot
                    .files
                    .get(first)
                    .map(|file| file.revision.clone())
                    .unwrap_or_default(),
            ));
            collected.push((path.clone(), diagnostic));
        }
    }
    let mut media_owners = BTreeMap::<String, (NodeKey, String)>::new();
    for (path, node) in &snapshot.output_files {
        let has_media = snapshot.media_outputs.contains_key(node);
        let has_text = snapshot.text_outputs.contains_key(node);
        if has_media && has_text {
            conflicted.insert(node.clone());
            let diagnostic = Diagnostic::new(
                DiagnosticCode::OUTPUT_OWNER_CONFLICT,
                Severity::Error,
                0..0,
                snapshot
                    .files
                    .get(path)
                    .map(|file| file.revision.clone())
                    .unwrap_or_default(),
            )
            .with_field("node")
            .with_expected("unique-output-owner");
            collected.push((path.clone(), diagnostic));
        }
        if path.ends_with(".json")
            && let Some((_, source)) = snapshot.media_outputs_by_file.get(path)
        {
            if let Some((first_node, first)) = media_owners.get(source) {
                conflicted.insert(node.clone());
                conflicted.insert(first_node.clone());
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::OUTPUT_OWNER_CONFLICT,
                    Severity::Error,
                    0..0,
                    snapshot
                        .files
                        .get(path)
                        .map(|file| file.revision.clone())
                        .unwrap_or_default(),
                )
                .with_field("src")
                .with_expected("unique-output-owner")
                .with_related(RelatedLocation::in_file(
                    first.clone(),
                    0..0,
                    snapshot
                        .files
                        .get(first)
                        .map(|file| file.revision.clone())
                        .unwrap_or_default(),
                ));
                collected.push((path.clone(), diagnostic));
            } else {
                media_owners.insert(source.clone(), (node.clone(), path.clone()));
            }
        }
    }
    for node in conflicted {
        snapshot.conflicted_outputs.insert(node, ());
    }
    let mut upstream_reported = BTreeSet::new();
    for row in snapshot.generation_nodes() {
        let Some(usages) = snapshot.raw_usages.get(row.file()) else {
            continue;
        };
        let source_scope = file_scope(snapshot, row.file());
        let mut invalid_paths = BTreeSet::new();
        for usage in usages {
            let Some(root) = usage.target.root() else {
                continue;
            };
            let Some(target_row) = root_row_in_allowed_scope(snapshot, &source_scope, root) else {
                continue;
            };
            if snapshot
                .files
                .get(&target_row.file)
                .is_some_and(|file| !file.valid)
            {
                invalid_paths.insert(target_row.file.clone());
            }
        }
        for invalid_path in invalid_paths {
            if !upstream_reported.insert((row.node_key(), invalid_path.clone())) {
                continue;
            }
            let diagnostic = Diagnostic::new(
                DiagnosticCode::UPSTREAM_SOURCE_INVALID,
                Severity::Error,
                row.definition().clone(),
                row.revision().to_owned(),
            )
            .with_field("upstream")
            .with_related(RelatedLocation::in_file(
                invalid_path.clone(),
                0..0,
                snapshot
                    .files
                    .get(&invalid_path)
                    .map(|file| file.revision.clone())
                    .unwrap_or_default(),
            ));
            collected.push((row.file().to_owned(), diagnostic));
        }
    }
    for (path, diagnostic) in collected {
        push_cross_diagnostic(snapshot, &path, diagnostic);
    }
}

fn rebuild_graph(snapshot: &mut SemanticSnapshot) {
    let mut graph = DependencyGraph::default();
    for (path, usages) in &snapshot.raw_usages {
        let source_scope = file_scope(snapshot, path);
        let owner = snapshot.rows_by_file.get(path).and_then(|addresses| {
            addresses
                .iter()
                .filter_map(|address| snapshot.rows.get(address))
                .find(|row| row.members.is_empty())
        });
        for usage in usages {
            if usage.role.as_deref() == Some("sequence") {
                continue;
            }
            let Some(target_root) = usage.target.root() else {
                continue;
            };
            if let Some(target_row) = root_row_in_allowed_scope(snapshot, &source_scope, target_root)
            {
                graph.add_file_edge(path.clone(), target_row.file.clone());
                if let Some(owner) = owner {
                    graph.add_edge_in(owner.node_key(), target_row.node_key());
                }
            }
        }
    }
    snapshot.graph = Arc::new(graph);
}

fn rebuild_cycles(snapshot: &mut SemanticSnapshot) {
    snapshot.cross_diagnostics.retain(|_, diagnostics| {
        diagnostics.retain(|diagnostic| diagnostic.code() != DiagnosticCode::DEPENDENCY_CYCLE);
        !diagnostics.is_empty()
    });
    let mut execution_graph = DependencyGraph::default();
    for row in snapshot.generation_nodes() {
        let key = row.node_key();
        for dependency in snapshot.dependencies_in(&key) {
            execution_graph.add_edge_in(key.clone(), dependency.clone());
        }
    }
    let components = execution_graph.strongly_connected_in();
    let mut collected_cycles: Vec<(String, Diagnostic)> = Vec::new();
    snapshot.cyclic_nodes.clear();
    for component in components {
        let nodes = component;
        if nodes.is_empty() {
            continue;
        }
        for node in &nodes {
            snapshot.cyclic_nodes.insert(node.clone(), ());
        }
        let mut diagnostic = Diagnostic::new(
            DiagnosticCode::DEPENDENCY_CYCLE,
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("cycle")
        .with_expected("an acyclic dependency graph");
        for node in &nodes {
            if let Some(row) = snapshot.row_by_key(node) {
                diagnostic = diagnostic.with_related(RelatedLocation::in_file(
                    row.file.clone(),
                    row.definition.clone(),
                    row.revision.clone(),
                ));
            }
        }
        let related = diagnostic.related().to_vec();
        for node in &nodes {
            if let Some(row) = snapshot.row_by_key(node) {
                let mut located = Diagnostic::new(
                    diagnostic.code(),
                    diagnostic.severity(),
                    row.definition.clone(),
                    row.revision.clone(),
                )
                .with_field("cycle")
                .with_expected("an acyclic dependency graph");
                for related in &related {
                    located = located.with_related(related.clone());
                }
                collected_cycles.push((row.file.clone(), located));
            }
        }
    }
    for (path, diagnostic) in collected_cycles {
        push_cross_diagnostic(snapshot, &path, diagnostic);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SelectorLabel {
    Name,
    Summary,
    Description,
    Anchor,
    Image,
    Output,
    FirstFrame,
    LastFrame,
    Time { milliseconds: u64 },
    Frame { index: u64 },
    Ratio { basis_points: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResolvedMedia {
    pub(crate) path: String,
    pub(crate) media_type: MediaType,
    pub(crate) selector: Option<SelectorValue>,
}

impl ResolvedMedia {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn media_type(&self) -> MediaType {
        self.media_type
    }

    pub fn selector(&self) -> Option<SelectorValue> {
        self.selector
    }

    fn with_selector(mut self, selector: Option<SelectorValue>) -> Self {
        self.selector = selector;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResolvedTarget {
    pub(crate) target: Target,
    pub(crate) address: String,
    pub(crate) category: SymbolCategory,
    pub(crate) display_name: String,
    pub(crate) display_path: String,
    pub(crate) selector_label: Option<SelectorLabel>,
    pub(crate) summary: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) anchor_en: Option<String>,
    pub(crate) output_text: Option<String>,
    pub(crate) media: Option<ResolvedMedia>,
    pub(crate) audio_media: Option<ResolvedMedia>,
    pub(crate) marker_time: Option<MarkerTime>,
    pub(crate) entity_kind: Option<EntityKind>,
    pub(crate) generation_kind: Option<GenerationKind>,
    pub(crate) scope: SymbolScope,
    pub(crate) source_symbol: Option<SymbolId>,
    pub(crate) definition: SourceLocation,
}

impl ResolvedTarget {
    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn category(&self) -> SymbolCategory {
        self.category
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn display_path(&self) -> &str {
        &self.display_path
    }

    pub fn selector_label(&self) -> Option<SelectorLabel> {
        self.selector_label
    }

    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn anchor_en(&self) -> Option<&str> {
        self.anchor_en.as_deref()
    }

    pub fn output_text(&self) -> Option<&str> {
        self.output_text.as_deref()
    }

    pub fn media(&self) -> Option<&ResolvedMedia> {
        self.media.as_ref()
    }

    pub fn audio_media(&self) -> Option<&ResolvedMedia> {
        self.audio_media.as_ref()
    }

    pub fn marker_time(&self) -> Option<&MarkerTime> {
        self.marker_time.as_ref()
    }

    pub fn entity_kind(&self) -> Option<EntityKind> {
        self.entity_kind
    }

    pub fn generation_kind(&self) -> Option<GenerationKind> {
        self.generation_kind
    }

    pub fn scope(&self) -> &SymbolScope {
        &self.scope
    }

    pub fn source_symbol(&self) -> Option<&SymbolId> {
        self.source_symbol.as_ref()
    }

    pub fn definition(&self) -> &SourceLocation {
        &self.definition
    }
}

fn selector_label(selector: SelectorValue) -> SelectorLabel {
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
        SelectorValue::Unknown => SelectorLabel::Name,
    }
}

fn selector_is_text(selector: SelectorValue) -> bool {
    matches!(
        selector,
        SelectorValue::Name
            | SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
    )
}

fn selector_is_frame(selector: SelectorValue) -> bool {
    matches!(
        selector,
        SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
    )
}

fn selector_allowed(row: &SymbolRow, selector: SelectorValue) -> Result<(), ResolutionFailure> {
    let forbidden = || {
        ResolutionFailure::new(
            ReferenceDiagnosticCode::SelectorForbidden,
            FailureSegment::Selector,
        )
        .with_expected("a selector valid for the referenced kind")
    };
    match row.category {
        SymbolCategory::Entity => match selector {
            SelectorValue::Name
            | SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image => Ok(()),
            SelectorValue::Output
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
            | SelectorValue::Unknown => Err(forbidden()),
        },
        SymbolCategory::Variant => match selector {
            SelectorValue::Name
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image => Ok(()),
            SelectorValue::Summary
            | SelectorValue::Output
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
            | SelectorValue::Unknown => Err(forbidden()),
        },
        SymbolCategory::Media => {
            let media_type = row.media_type().unwrap_or(MediaType::Other);
            match selector {
                SelectorValue::Name => Ok(()),
                SelectorValue::Image if media_type.is_image() || media_type.is_video() => Ok(()),
                SelectorValue::First
                | SelectorValue::Last
                | SelectorValue::Time(_)
                | SelectorValue::Frame(_)
                | SelectorValue::Ratio(_)
                    if media_type.is_video() =>
                {
                    Ok(())
                }
                SelectorValue::Summary
                | SelectorValue::Desc
                | SelectorValue::Anchor
                | SelectorValue::Output
                | SelectorValue::Image
                | SelectorValue::First
                | SelectorValue::Last
                | SelectorValue::Time(_)
                | SelectorValue::Frame(_)
                | SelectorValue::Ratio(_)
                | SelectorValue::Unknown => Err(forbidden()),
            }
        }
        SymbolCategory::GenerationNode => {
            let generation_kind = row.generation_kind().unwrap_or(GenerationKind::Text);
            match selector {
                SelectorValue::Name | SelectorValue::Output => Ok(()),
                SelectorValue::Image
                    if generation_kind == GenerationKind::Image
                        || generation_kind == GenerationKind::Video =>
                {
                    Ok(())
                }
                SelectorValue::First
                | SelectorValue::Last
                | SelectorValue::Time(_)
                | SelectorValue::Frame(_)
                | SelectorValue::Ratio(_)
                    if generation_kind == GenerationKind::Video =>
                {
                    Ok(())
                }
                SelectorValue::Summary
                | SelectorValue::Desc
                | SelectorValue::Anchor
                | SelectorValue::Image
                | SelectorValue::First
                | SelectorValue::Last
                | SelectorValue::Time(_)
                | SelectorValue::Frame(_)
                | SelectorValue::Ratio(_)
                | SelectorValue::Unknown => Err(forbidden()),
            }
        }
        SymbolCategory::Document => match selector {
            SelectorValue::Name | SelectorValue::Summary => Ok(()),
            SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image
            | SelectorValue::Output
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
            | SelectorValue::Unknown => Err(forbidden()),
        },
        SymbolCategory::Section => match selector {
            SelectorValue::Name => Ok(()),
            SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image
            | SelectorValue::Output
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
            | SelectorValue::Unknown => Err(forbidden()),
        },
        SymbolCategory::TimeMarker => match selector {
            SelectorValue::Name => Ok(()),
            SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image
            | SelectorValue::Output
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_)
            | SelectorValue::Unknown => Err(forbidden()),
        },
        SymbolCategory::Project => Err(forbidden()),
    }
}

fn media_display_name(snapshot: &SemanticSnapshot, path: &str) -> String {
    let fallback = path
        .rsplit_once('/')
        .map(|(_, name)| name)
        .unwrap_or(path)
        .to_owned();
    snapshot
        .rows
        .values()
        .find(|row| row.category == SymbolCategory::Media && row.media_source() == Some(path))
        .map(|row| row.display_name.clone())
        .unwrap_or(fallback)
}

fn resolve_media_path(
    snapshot: &SemanticSnapshot,
    target: &Target,
    path: &str,
) -> Result<ResolvedTarget, ResolutionFailure> {
    let media_type = confirmed_media_type(snapshot, path, MediaType::from_path(path));
    let selector = target.selector();
    let forbidden = || {
        ResolutionFailure::new(
            ReferenceDiagnosticCode::SelectorForbidden,
            FailureSegment::Selector,
        )
        .with_expected("a selector valid for raw media")
    };
    match selector {
        None => {}
        Some(SelectorValue::Image) if media_type.is_image() || media_type.is_video() => {}
        Some(
            SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_),
        ) if media_type.is_video() => {}
        Some(_) => return Err(forbidden()),
    }
    if let Some(facts) = snapshot.facts.get(path)
        && let Some(error) = facts.error()
    {
        return Err(ResolutionFailure::new(
            ReferenceDiagnosticCode::MediaMissing,
            FailureSegment::Root,
        )
        .with_expected(error.as_str()));
    }
    let display_name = media_display_name(snapshot, path);
    Ok(ResolvedTarget {
        target: target.clone(),
        address: target.address_text(),
        category: SymbolCategory::Media,
        display_name: display_name.clone(),
        display_path: display_name,
        selector_label: selector.map(selector_label),
        summary: None,
        description: None,
        anchor_en: None,
        output_text: None,
        media: Some(ResolvedMedia {
            path: path.to_owned(),
            media_type,
            selector,
        }),
        audio_media: None,
        marker_time: None,
        entity_kind: None,
        generation_kind: None,
        scope: SymbolScope::Global,
        source_symbol: None,
        definition: SourceLocation::new(path.to_owned(), 0..0, ""),
    })
}

fn select_row<'a>(
    snapshot: &'a SemanticSnapshot,
    root_row: &'a SymbolRow,
    members: &[SymbolId],
) -> Result<&'a SymbolRow, ResolutionFailure> {
    let missing = |index: usize| {
        ResolutionFailure::new(
            ReferenceDiagnosticCode::MemberMissing,
            FailureSegment::Member(index),
        )
    };
    let max_members = match root_row.category {
        SymbolCategory::Entity => 2,
        SymbolCategory::Document | SymbolCategory::GenerationNode => 1,
        SymbolCategory::Variant
        | SymbolCategory::Media
        | SymbolCategory::Section
        | SymbolCategory::TimeMarker
        | SymbolCategory::Project => 0,
    };
    if members.len() > max_members {
        return Err(missing(max_members));
    }
    let mut address = root_row.address.clone();
    for (index, member) in members.iter().enumerate() {
        address.push('/');
        address.push_str(member.as_str());
        let key = root_row.scope.qualified_address(&address);
        let Some(row) = snapshot.rows.get(&key) else {
            return Err(missing(index));
        };
        let expected = match (root_row.category, index) {
            (SymbolCategory::Entity, 0) => SymbolCategory::Variant,
            (SymbolCategory::Entity, 1) => SymbolCategory::Media,
            (SymbolCategory::Document, 0) => SymbolCategory::Section,
            (SymbolCategory::GenerationNode, 0) => SymbolCategory::TimeMarker,
            (
                SymbolCategory::Entity
                | SymbolCategory::Variant
                | SymbolCategory::Media
                | SymbolCategory::Document
                | SymbolCategory::GenerationNode
                | SymbolCategory::Section
                | SymbolCategory::TimeMarker
                | SymbolCategory::Project,
                _,
            ) => return Err(missing(index)),
        };
        if row.category != expected {
            return Err(missing(index));
        }
        if index + 1 == members.len() {
            return Ok(row);
        }
    }
    Ok(root_row)
}

fn entity_display_path(snapshot: &SemanticSnapshot, row: &SymbolRow) -> String {
    let root_key = row.scope.qualified_address(row.root.as_str());
    let entity_name = snapshot.rows.get(&root_key).map_or_else(
        || row.display_name.clone(),
        |root| root.display_name.clone(),
    );
    match row.category {
        SymbolCategory::Entity => entity_name,
        SymbolCategory::Variant => {
            if row.members.len() == 1 && row.members[0].is_base_variant() {
                entity_name
            } else {
                format!("{entity_name} · {}", row.display_name)
            }
        }
        SymbolCategory::Media => {
            let variant_key = row
                .members
                .first()
                .map(|variant| row.scope.qualified_address(&format!("{}/{}", row.root, variant)));
            let variant_name = variant_key
                .as_deref()
                .and_then(|key| snapshot.rows.get(key))
                .map(|variant| variant.display_name.as_str())
                .unwrap_or_default();
            format!("{entity_name} · {variant_name} · {}", row.display_name)
        }
        SymbolCategory::Section | SymbolCategory::TimeMarker => {
            let parent = snapshot
                .rows
                .get(&root_key)
                .map(|root| root.display_name.clone())
                .unwrap_or_default();
            format!("{parent} · {}", row.display_name)
        }
        SymbolCategory::GenerationNode | SymbolCategory::Document | SymbolCategory::Project => {
            row.display_name.clone()
        }
    }
}

fn output_media(row: &SymbolRow, snapshot: &SemanticSnapshot) -> Option<ResolvedMedia> {
    snapshot
        .media_outputs
        .get(&row.node_key())
        .map(|path| ResolvedMedia {
            path: path.clone(),
            media_type: confirmed_media_type(snapshot, path, media_type_of(path)),
            selector: None,
        })
}

fn audio_media_of(snapshot: &SemanticSnapshot, row: &SymbolRow) -> Option<ResolvedMedia> {
    if !matches!(
        row.category,
        SymbolCategory::Entity | SymbolCategory::Variant
    ) {
        return None;
    }
    let addresses = snapshot.rows_by_file.get(&row.file)?;
    let media_owner_local = match row.category {
        SymbolCategory::Entity => {
            let base = format!("{}/{}", row.address, SymbolId::DEFAULT_VARIANT);
            if snapshot
                .rows
                .contains_key(&row.scope.qualified_address(&base))
            {
                base
            } else {
                row.address.clone()
            }
        }
        SymbolCategory::Variant => row.address.clone(),
        SymbolCategory::Media
        | SymbolCategory::Document
        | SymbolCategory::GenerationNode
        | SymbolCategory::Section
        | SymbolCategory::TimeMarker
        | SymbolCategory::Project => return None,
    };
    let media_owner = row.scope.qualified_address(&media_owner_local);
    let media_prefix = format!("{media_owner}/");
    for address in addresses {
        let Some(child) = snapshot.rows.get(address) else {
            continue;
        };
        if child.category == SymbolCategory::Media
            && address.starts_with(&media_prefix)
            && let (Some(path), Some(declared)) = (child.media_source(), child.media_type())
        {
            let media_type = confirmed_media_type(snapshot, path, declared);
            if media_type.is_audio() {
                return Some(ResolvedMedia {
                    path: path.to_owned(),
                    media_type,
                    selector: None,
                });
            }
        }
    }
    None
}

fn resolve_root_row<'a>(
    snapshot: &'a SemanticSnapshot,
    source_scope: &SymbolScope,
    root: &SymbolId,
) -> Result<&'a SymbolRow, ResolutionFailure> {
    let ambiguous = |key: &NodeKey| {
        let mut failure =
            ResolutionFailure::new(ReferenceDiagnosticCode::RootAmbiguous, FailureSegment::Root);
        for row in snapshot.rows_for_root(key) {
            failure = failure.with_related(RelatedLocation::in_file(
                row.file.clone(),
                row.definition.clone(),
                row.revision.clone(),
            ));
        }
        failure
    };
    if !source_scope.is_global() {
        let local = NodeKey::new(source_scope.clone(), root.clone());
        if snapshot.duplicate_roots.contains_key(&local) {
            return Err(ambiguous(&local));
        }
        if let Some(row) = snapshot.row_by_key(&local) {
            return Ok(row);
        }
    }
    let global = NodeKey::global(root.clone());
    if snapshot.duplicate_roots.contains_key(&global) {
        return Err(ambiguous(&global));
    }
    if let Some(row) = snapshot.row_by_key(&global) {
        return Ok(row);
    }
    let mut related = Vec::new();
    for key in snapshot.root_rows.keys() {
        if key.id() != root || key.scope() == &SymbolScope::Global || key.scope() == source_scope {
            continue;
        }
        for row in snapshot.rows_for_root(key) {
            related.push(RelatedLocation::in_file(
                row.file.clone(),
                row.definition.clone(),
                row.revision.clone(),
            ));
        }
    }
    if !related.is_empty() {
        related.sort_by(|left, right| {
            left.path()
                .cmp(&right.path())
                .then_with(|| left.range().start.cmp(&right.range().start))
                .then_with(|| left.range().end.cmp(&right.range().end))
        });
        let mut failure =
            ResolutionFailure::new(ReferenceDiagnosticCode::ScopeViolation, FailureSegment::Root);
        for location in related {
            failure = failure.with_related(location);
        }
        return Err(failure);
    }
    Err(ResolutionFailure::new(
        ReferenceDiagnosticCode::RootMissing,
        FailureSegment::Root,
    ))
}

pub(crate) fn resolve_internal(
    snapshot: &SemanticSnapshot,
    target: &Target,
) -> Result<ResolvedTarget, ResolutionFailure> {
    resolve_internal_in_scope(snapshot, &SymbolScope::Global, target)
}

pub(crate) fn resolve_internal_in_scope(
    snapshot: &SemanticSnapshot,
    source_scope: &SymbolScope,
    target: &Target,
) -> Result<ResolvedTarget, ResolutionFailure> {
    if let Some(path) = target.media_path() {
        return resolve_media_path(snapshot, target, path);
    }
    let root = target.root().ok_or_else(|| {
        ResolutionFailure::new(ReferenceDiagnosticCode::RootMissing, FailureSegment::Root)
    })?;
    let root_row = resolve_root_row(snapshot, source_scope, root)?;
    let members = target.members();
    let selected_row = select_row(snapshot, root_row, members)?;
    let collapsed = if root_row.category == SymbolCategory::Entity
        && members.first().is_some_and(SymbolId::is_base_variant)
    {
        if members.len() == 1 {
            root_row.address.clone()
        } else {
            selected_row.address.clone()
        }
    } else {
        selected_row.address.clone()
    };
    let row = if collapsed == root_row.address {
        root_row
    } else {
        selected_row
    };
    let selector = target.selector();
    if let Some(selector) = selector {
        selector_allowed(row, selector)?;
    }
    let display_name = row.display_name.clone();
    let display_path = entity_display_path(snapshot, row);
    let mut output_text = None;
    let mut media = None;
    let mut marker_time = None;
    match row.category {
        SymbolCategory::GenerationNode => match selector {
            Some(SelectorValue::Output) => {
                if let Some(output) = snapshot.text_outputs.get(&row.node_key()) {
                    output_text = Some(output.body().to_owned());
                } else if let Some(found) = output_media(row, snapshot) {
                    media = Some(found);
                }
            }
            Some(
                SelectorValue::Image
                | SelectorValue::First
                | SelectorValue::Last
                | SelectorValue::Time(_)
                | SelectorValue::Frame(_)
                | SelectorValue::Ratio(_),
            ) => {
                media = output_media(row, snapshot).map(|found| found.with_selector(selector));
            }
            Some(
                SelectorValue::Name
                | SelectorValue::Summary
                | SelectorValue::Desc
                | SelectorValue::Anchor
                | SelectorValue::Unknown,
            )
            | None => {
                media = output_media(row, snapshot);
                if row.generation_kind() == Some(GenerationKind::Text) {
                    output_text = snapshot
                        .text_outputs
                        .get(&row.node_key())
                        .map(|output| output.body().to_owned());
                }
            }
        },
        SymbolCategory::TimeMarker => {
            marker_time = row.marker_time().cloned();
            media = snapshot
                .media_outputs
                .get(&row.node_key())
                .map(|path| ResolvedMedia {
                    path: path.clone(),
                    media_type: confirmed_media_type(snapshot, path, media_type_of(path)),
                    selector: None,
                });
        }
        SymbolCategory::Media => {
            if let (Some(source), Some(media_type)) = (row.media_source(), row.media_type()) {
                let media_type = confirmed_media_type(snapshot, source, media_type);
                media = Some(ResolvedMedia {
                    path: source.to_owned(),
                    media_type,
                    selector: selector.filter(|value| {
                        matches!(value, SelectorValue::Image) || selector_is_frame(*value)
                    }),
                });
            }
        }
        SymbolCategory::Entity | SymbolCategory::Variant => {
            let source = row.media_source().map(str::to_owned);
            let media_type = row.media_type();
            if let Some(selector) = selector {
                if selector == SelectorValue::Image {
                    match (source, media_type) {
                        (Some(path), Some(declared)) => {
                            let media_type = confirmed_media_type(snapshot, &path, declared);
                            if media_type.is_image() || media_type.is_video() {
                                media = Some(ResolvedMedia {
                                    path,
                                    media_type,
                                    selector: Some(SelectorValue::Image),
                                });
                            } else {
                                return Err(ResolutionFailure::new(
                                    ReferenceDiagnosticCode::MediaMissing,
                                    FailureSegment::Selector,
                                ));
                            }
                        }
                        (Some(_), None) | (None, _) => {
                            return Err(ResolutionFailure::new(
                                ReferenceDiagnosticCode::MediaMissing,
                                FailureSegment::Selector,
                            ));
                        }
                    }
                }
            } else if let (Some(path), Some(declared)) = (source, media_type) {
                media = Some(ResolvedMedia {
                    path: path.clone(),
                    media_type: confirmed_media_type(snapshot, &path, declared),
                    selector: None,
                });
            }
        }
        SymbolCategory::Document | SymbolCategory::Section | SymbolCategory::Project => {}
    }
    if selector == Some(SelectorValue::Image)
        && media.is_none()
        && row.category != SymbolCategory::GenerationNode
    {
        return Err(ResolutionFailure::new(
            ReferenceDiagnosticCode::MediaMissing,
            FailureSegment::Selector,
        ));
    }
    let audio_media = audio_media_of(snapshot, row);
    Ok(ResolvedTarget {
        target: target.clone(),
        address: collapsed,
        category: row.category,
        display_name,
        display_path,
        selector_label: selector.map(selector_label),
        summary: row.summary().map(str::to_owned),
        description: row.description().map(str::to_owned),
        anchor_en: row.anchor_en().map(str::to_owned),
        output_text,
        media,
        audio_media,
        marker_time,
        entity_kind: row.entity_kind(),
        generation_kind: row.generation_kind(),
        scope: row.scope.clone(),
        source_symbol: Some(row.root.clone()),
        definition: row.location(),
    })
}

pub fn resolve_in_scope(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    target: &Target,
) -> Result<ResolvedTarget, Diagnostic> {
    match resolve_internal_in_scope(snapshot, scope, target) {
        Ok(resolved) => Ok(resolved),
        Err(failure) => Err(failure.diagnostic("", &canonical_segments(target))),
    }
}

pub fn resolve(snapshot: &SemanticSnapshot, target: &Target) -> Result<ResolvedTarget, Diagnostic> {
    resolve_in_scope(snapshot, &SymbolScope::Global, target)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum AudioMode {
    Tts,
    Music,
    SoundEffect,
}

impl AudioMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "tts" => Some(Self::Tts),
            "music" => Some(Self::Music),
            "sfx" => Some(Self::SoundEffect),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tts => "tts",
            Self::Music => "music",
            Self::SoundEffect => "sfx",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextPromptPolicy {
    pub(crate) vision: bool,
    pub(crate) doc_glossary: bool,
}

impl TextPromptPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_vision(mut self, vision: bool) -> Self {
        self.vision = vision;
        self
    }

    pub fn with_doc_glossary(mut self, doc_glossary: bool) -> Self {
        self.doc_glossary = doc_glossary;
        self
    }

    pub fn vision(&self) -> bool {
        self.vision
    }

    pub fn doc_glossary(&self) -> bool {
        self.doc_glossary
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum InputRole {
    FirstFrame,
    LastFrame,
    ReferenceImage,
    StyleReference,
    InpaintMask,
    ControlDepth,
    ControlPose,
    ReferenceVideo,
    VoiceReference,
    AudioReference,
    BackgroundAudio,
    LipSyncAudio,
    SystemContext,
    Attachment,
    Sequence,
}

impl InputRole {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "first-frame" => Some(Self::FirstFrame),
            "last-frame" => Some(Self::LastFrame),
            "reference-image" => Some(Self::ReferenceImage),
            "style-reference" => Some(Self::StyleReference),
            "inpaint-mask" => Some(Self::InpaintMask),
            "control-depth" => Some(Self::ControlDepth),
            "control-pose" => Some(Self::ControlPose),
            "reference-video" => Some(Self::ReferenceVideo),
            "voice-reference" => Some(Self::VoiceReference),
            "audio-reference" => Some(Self::AudioReference),
            "background-audio" => Some(Self::BackgroundAudio),
            "lip-sync-audio" => Some(Self::LipSyncAudio),
            "system-context" => Some(Self::SystemContext),
            "attachment" => Some(Self::Attachment),
            "sequence" => Some(Self::Sequence),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstFrame => "first-frame",
            Self::LastFrame => "last-frame",
            Self::ReferenceImage => "reference-image",
            Self::StyleReference => "style-reference",
            Self::InpaintMask => "inpaint-mask",
            Self::ControlDepth => "control-depth",
            Self::ControlPose => "control-pose",
            Self::ReferenceVideo => "reference-video",
            Self::VoiceReference => "voice-reference",
            Self::AudioReference => "audio-reference",
            Self::BackgroundAudio => "background-audio",
            Self::LipSyncAudio => "lip-sync-audio",
            Self::SystemContext => "system-context",
            Self::Attachment => "attachment",
            Self::Sequence => "sequence",
        }
    }

    pub fn media_type(self) -> Option<MediaType> {
        match self {
            Self::FirstFrame
            | Self::LastFrame
            | Self::ReferenceImage
            | Self::StyleReference
            | Self::InpaintMask
            | Self::ControlDepth
            | Self::ControlPose => Some(MediaType::Image),
            Self::ReferenceVideo => Some(MediaType::Video),
            Self::VoiceReference
            | Self::AudioReference
            | Self::BackgroundAudio
            | Self::LipSyncAudio => Some(MediaType::Audio),
            Self::SystemContext | Self::Sequence => None,
            Self::Attachment => None,
        }
    }

    pub fn is_audio(self) -> bool {
        matches!(
            self,
            Self::VoiceReference
                | Self::AudioReference
                | Self::BackgroundAudio
                | Self::LipSyncAudio
        )
    }

    pub fn is_video(self) -> bool {
        matches!(self, Self::ReferenceVideo)
    }

    pub fn is_single_value(self) -> bool {
        matches!(
            self,
            Self::FirstFrame
                | Self::LastFrame
                | Self::StyleReference
                | Self::SystemContext
                | Self::VoiceReference
                | Self::LipSyncAudio
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Consumer {
    ImagePrompt,
    VideoPrompt,
    AudioPrompt(AudioMode),
    TextPrompt(TextPromptPolicy),
    Input(InputRole),
    ExpandedDocument,
    EntityDescription,
    Chat,
    Display,
}

impl Consumer {
    fn is_audio(&self) -> bool {
        matches!(self, Self::AudioPrompt(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ParameterValueType {
    Text,
    Integer,
    Number,
    Boolean,
    Enum,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParameterRule {
    pub(crate) value_type: ParameterValueType,
    pub(crate) required: bool,
    pub(crate) allowed_values: Option<BTreeSet<String>>,
    pub(crate) numeric_range: Option<(i64, i64)>,
    pub(crate) default_value: Option<String>,
    pub(crate) audio_modes: Option<BTreeSet<AudioMode>>,
}

impl ParameterRule {
    pub fn new(value_type: ParameterValueType) -> Self {
        Self {
            value_type,
            required: false,
            allowed_values: None,
            numeric_range: None,
            default_value: None,
            audio_modes: None,
        }
    }

    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn with_allowed_values(
        mut self,
        values: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.allowed_values = Some(values.into_iter().map(Into::into).collect());
        self
    }

    pub fn with_numeric_range(mut self, minimum: i64, maximum: i64) -> Self {
        self.numeric_range = Some((minimum, maximum));
        self
    }

    pub fn with_default(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    pub fn with_audio_modes(mut self, modes: impl IntoIterator<Item = AudioMode>) -> Self {
        self.audio_modes = Some(modes.into_iter().collect());
        self
    }

    pub fn value_type(&self) -> ParameterValueType {
        self.value_type
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn default_value(&self) -> Option<&str> {
        self.default_value.as_deref()
    }

    pub fn applies_to(&self, mode: Option<AudioMode>) -> bool {
        match &self.audio_modes {
            Some(modes) => mode.is_some_and(|mode| modes.contains(&mode)),
            None => true,
        }
    }

    pub fn validate(&self, value: &str) -> Result<(), String> {
        if let Some(allowed) = &self.allowed_values
            && !allowed.contains(value)
        {
            return Err(format!(
                "one of {}",
                allowed.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        match self.value_type {
            ParameterValueType::Text => Ok(()),
            ParameterValueType::Integer => match value.parse::<i64>() {
                Ok(parsed) => self.validate_range(parsed),
                Err(_) => Err("an integer".to_owned()),
            },
            ParameterValueType::Number => match value.parse::<f64>() {
                Ok(parsed) if parsed.is_finite() => match self.numeric_range {
                    Some((minimum, maximum)) => {
                        let minimum = minimum as f64;
                        let maximum = maximum as f64;
                        if parsed >= minimum && parsed <= maximum {
                            Ok(())
                        } else {
                            Err(format!("a number from {minimum} to {maximum}"))
                        }
                    }
                    None => Ok(()),
                },
                Ok(_) | Err(_) => Err("a number".to_owned()),
            },
            ParameterValueType::Boolean => {
                if value == "true" || value == "false" {
                    Ok(())
                } else {
                    Err("true or false".to_owned())
                }
            }
            ParameterValueType::Enum => Ok(()),
        }
    }

    fn validate_range(&self, parsed: i64) -> Result<(), String> {
        match self.numeric_range {
            Some((minimum, maximum)) => {
                if parsed >= minimum && parsed <= maximum {
                    Ok(())
                } else {
                    Err(format!("an integer from {minimum} to {maximum}"))
                }
            }
            None => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PromptMarkerPolicy {
    image: bool,
    video: bool,
    audio: bool,
}

impl Default for PromptMarkerPolicy {
    fn default() -> Self {
        Self {
            image: true,
            video: true,
            audio: true,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ModelSchema {
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) mode: Option<AudioMode>,
    pub(crate) catalog_version: String,
    pub(crate) parameters: BTreeMap<String, ParameterRule>,
    pub(crate) image_slots: usize,
    pub(crate) video_slots: usize,
    pub(crate) audio_slots: usize,
    pub(crate) style_slots: usize,
    pub(crate) vision: bool,
    pub(crate) roles: BTreeSet<InputRole>,
    pub(crate) voice_parameter: Option<String>,
    pub(crate) language_parameter: Option<String>,
    pub(crate) provider_schema_digest: Option<String>,
    pub(crate) prompt_markers: PromptMarkerPolicy,
    pub(crate) prefer_english_anchor: bool,
    schema_digest_cache: OnceLock<String>,
}

impl PartialEq for ModelSchema {
    fn eq(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.model == other.model
            && self.mode == other.mode
            && self.catalog_version == other.catalog_version
            && self.parameters == other.parameters
            && self.image_slots == other.image_slots
            && self.video_slots == other.video_slots
            && self.audio_slots == other.audio_slots
            && self.style_slots == other.style_slots
            && self.vision == other.vision
            && self.roles == other.roles
            && self.voice_parameter == other.voice_parameter
            && self.language_parameter == other.language_parameter
            && self.provider_schema_digest == other.provider_schema_digest
            && self.prompt_markers == other.prompt_markers
            && self.prefer_english_anchor == other.prefer_english_anchor
    }
}

impl Eq for ModelSchema {}

impl ModelSchema {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            mode: None,
            catalog_version: String::new(),
            parameters: BTreeMap::new(),
            image_slots: 0,
            video_slots: 0,
            audio_slots: 0,
            style_slots: 0,
            vision: false,
            roles: BTreeSet::new(),
            voice_parameter: None,
            language_parameter: None,
            provider_schema_digest: None,
            prompt_markers: PromptMarkerPolicy::default(),
            prefer_english_anchor: false,
            schema_digest_cache: OnceLock::new(),
        }
    }

    pub fn with_mode(mut self, mode: AudioMode) -> Self {
        self.mode = Some(mode);
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_catalog_version(mut self, version: impl Into<String>) -> Self {
        self.catalog_version = version.into();
        self
    }

    pub fn with_parameter(mut self, name: impl Into<String>, rule: ParameterRule) -> Self {
        self.parameters.insert(name.into(), rule);
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_capacity(
        mut self,
        image_slots: usize,
        video_slots: usize,
        audio_slots: usize,
    ) -> Self {
        self.image_slots = image_slots;
        self.video_slots = video_slots;
        self.audio_slots = audio_slots;
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_style_slots(mut self, style_slots: usize) -> Self {
        self.style_slots = style_slots;
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_vision(mut self, vision: bool) -> Self {
        self.vision = vision;
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_role(mut self, role: InputRole) -> Self {
        self.roles.insert(role);
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_voice_parameter(mut self, name: impl Into<String>) -> Self {
        self.voice_parameter = Some(name.into());
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_language_parameter(mut self, name: impl Into<String>) -> Self {
        self.language_parameter = Some(name.into());
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_provider_schema_digest(mut self, digest: impl Into<String>) -> Self {
        self.provider_schema_digest = Some(digest.into());
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_prompt_markers(mut self, image: bool, video: bool, audio: bool) -> Self {
        self.prompt_markers = PromptMarkerPolicy { image, video, audio };
        self.schema_digest_cache = OnceLock::new();
        self
    }

    pub fn with_prefer_english_anchor(mut self, value: bool) -> Self {
        self.prefer_english_anchor = value;
        self
    }

    fn schema_digest(&self) -> &str {
        self.schema_digest_cache.get_or_init(|| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"openflow.model-schema.v1");
            update_hash(&mut hasher, self.provider());
            update_hash(&mut hasher, self.model());
            match self.mode {
                Some(mode) => {
                    hasher.update(&[1]);
                    update_hash(&mut hasher, mode.as_str());
                }
                None => {
                    hasher.update(&[0]);
                }
            }
            hasher.update(b"section:parameters");
            hasher.update(&(self.parameters.len() as u64).to_le_bytes());
            for (name, rule) in &self.parameters {
                update_hash(&mut hasher, name);
                match rule.value_type() {
                    ParameterValueType::Text => hasher.update(b"parameter:text"),
                    ParameterValueType::Integer => hasher.update(b"parameter:integer"),
                    ParameterValueType::Number => hasher.update(b"parameter:number"),
                    ParameterValueType::Boolean => hasher.update(b"parameter:boolean"),
                    ParameterValueType::Enum => hasher.update(b"parameter:enum"),
                };
                hasher.update(&[rule.required() as u8]);
                match &rule.allowed_values {
                    Some(values) => {
                        hasher.update(&[1]);
                        hasher.update(&(values.len() as u64).to_le_bytes());
                        for value in values {
                            update_hash(&mut hasher, value);
                        }
                    }
                    None => {
                        hasher.update(&[0]);
                    }
                }
                match rule.numeric_range {
                    Some((minimum, maximum)) => {
                        hasher.update(&[1]);
                        hasher.update(&minimum.to_le_bytes());
                        hasher.update(&maximum.to_le_bytes());
                    }
                    None => {
                        hasher.update(&[0]);
                    }
                }
                match &rule.default_value {
                    Some(default) => {
                        hasher.update(&[1]);
                        update_hash(&mut hasher, default);
                    }
                    None => {
                        hasher.update(&[0]);
                    }
                }
                match &rule.audio_modes {
                    Some(modes) => {
                        hasher.update(&[1]);
                        hasher.update(&(modes.len() as u64).to_le_bytes());
                        for mode in modes {
                            update_hash(&mut hasher, mode.as_str());
                        }
                    }
                    None => {
                        hasher.update(&[0]);
                    }
                }
            }
            hasher.update(b"section:slots");
            hasher.update(&(self.image_slots as u64).to_le_bytes());
            hasher.update(&(self.video_slots as u64).to_le_bytes());
            hasher.update(&(self.audio_slots as u64).to_le_bytes());
            hasher.update(&(self.style_slots as u64).to_le_bytes());
            hasher.update(&[self.vision as u8]);
            hasher.update(b"section:roles");
            hasher.update(&(self.roles.len() as u64).to_le_bytes());
            for role in &self.roles {
                update_hash(&mut hasher, role.as_str());
            }
            match &self.voice_parameter {
                Some(parameter) => {
                    hasher.update(&[1]);
                    update_hash(&mut hasher, parameter);
                }
                None => {
                    hasher.update(&[0]);
                }
            }
            match &self.language_parameter {
                Some(parameter) => {
                    hasher.update(&[1]);
                    update_hash(&mut hasher, parameter);
                }
                None => {
                    hasher.update(&[0]);
                }
            }
            if let Some(digest) = &self.provider_schema_digest {
                hasher.update(b"section:provider-schema");
                update_hash(&mut hasher, digest);
            }
            hasher.update(b"section:prompt-markers");
            hasher.update(&[
                self.prompt_markers.image as u8,
                self.prompt_markers.video as u8,
                self.prompt_markers.audio as u8,
            ]);
            hasher.finalize().to_hex().to_string()
        })
        .as_str()
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn mode(&self) -> Option<AudioMode> {
        self.mode
    }

    pub fn catalog_version(&self) -> &str {
        &self.catalog_version
    }

    pub fn parameter(&self, name: &str) -> Option<&ParameterRule> {
        self.parameters.get(name)
    }

    pub fn parameters(&self) -> &BTreeMap<String, ParameterRule> {
        &self.parameters
    }

    pub fn image_slots(&self) -> usize {
        self.image_slots
    }

    pub fn video_slots(&self) -> usize {
        self.video_slots
    }

    pub fn audio_slots(&self) -> usize {
        self.audio_slots
    }

    pub fn style_slots(&self) -> usize {
        self.style_slots
    }

    pub fn vision(&self) -> bool {
        self.vision
    }

    pub fn prompt_markers(&self, media_type: MediaType) -> bool {
        match media_type {
            MediaType::Image => self.prompt_markers.image,
            MediaType::Video => self.prompt_markers.video,
            MediaType::Audio => self.prompt_markers.audio,
            MediaType::Other => false,
        }
    }

    pub fn prefer_english_anchor(&self) -> bool {
        self.prefer_english_anchor
    }

    pub fn accepts(&self, role: InputRole) -> bool {
        self.roles.contains(&role)
    }

    pub fn voice_parameter(&self) -> Option<&str> {
        self.voice_parameter.as_deref()
    }

    pub fn language_parameter(&self) -> Option<&str> {
        self.language_parameter.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MediaFactCategory {
    MediaType,
    Size,
    Duration,
    FrameSchedule,
    SourceDigest,
}

impl MediaFactCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MediaType => "media_type",
            Self::Size => "size",
            Self::Duration => "duration",
            Self::FrameSchedule => "frame_schedule",
            Self::SourceDigest => "source_digest",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFactRequest {
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) category: MediaFactCategory,
}

impl MediaFactRequest {
    pub fn new(
        path: impl Into<String>,
        revision: impl Into<String>,
        category: MediaFactCategory,
    ) -> Self {
        Self {
            path: path.into(),
            revision: revision.into(),
            category,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn category(&self) -> MediaFactCategory {
        self.category
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MediaFactError {
    Missing,
    Unreadable,
    Unsupported,
}

impl MediaFactError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFactEntry {
    pub(crate) media_type: Option<MediaType>,
    pub(crate) size: Option<u64>,
    pub(crate) source_digest: Option<String>,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) duration: Option<TimeMilliseconds>,
    pub(crate) frame_times: Option<Vec<TimeMilliseconds>>,
    pub(crate) error: Option<MediaFactError>,
}

impl MediaFactEntry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_media_type(mut self, media_type: MediaType) -> Self {
        self.media_type = Some(media_type);
        self
    }

    pub fn with_size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }

    pub fn with_source_digest(mut self, digest: impl Into<String>) -> Self {
        self.source_digest = Some(digest.into());
        self
    }

    pub fn with_dimensions(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }

    pub fn with_duration(mut self, duration: TimeMilliseconds) -> Self {
        self.duration = Some(duration);
        self
    }

    pub fn with_frame_times(mut self, frame_times: Vec<TimeMilliseconds>) -> Self {
        self.frame_times = Some(frame_times);
        self
    }

    pub fn with_error(mut self, error: MediaFactError) -> Self {
        self.error = Some(error);
        self
    }

    pub fn media_type(&self) -> Option<MediaType> {
        self.media_type
    }

    pub fn size(&self) -> Option<u64> {
        self.size
    }

    pub fn source_digest(&self) -> Option<&str> {
        self.source_digest.as_deref()
    }

    pub fn width(&self) -> Option<u32> {
        self.width
    }

    pub fn height(&self) -> Option<u32> {
        self.height
    }

    pub fn duration(&self) -> Option<TimeMilliseconds> {
        self.duration
    }

    pub fn frame_times(&self) -> Option<&[TimeMilliseconds]> {
        self.frame_times.as_deref()
    }

    pub fn error(&self) -> Option<MediaFactError> {
        self.error
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFactResult {
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) entry: MediaFactEntry,
}

impl MediaFactResult {
    pub fn new(
        path: impl Into<String>,
        revision: impl Into<String>,
        entry: MediaFactEntry,
    ) -> Self {
        Self {
            path: path.into(),
            revision: revision.into(),
            entry,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn entry(&self) -> &MediaFactEntry {
        &self.entry
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaFacts {
    entries: BTreeMap<String, MediaFactEntry>,
}

impl MediaFacts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, path: impl Into<String>, entry: MediaFactEntry) {
        self.entries.insert(path.into(), entry);
    }

    pub fn get(&self, path: &str) -> Option<&MediaFactEntry> {
        self.entries.get(path)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &MediaFactEntry)> {
        self.entries.iter()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedParams {
    values: BTreeMap<String, String>,
}

impl TypedParams {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.values.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PromptPart {
    Text(String),
    Slot(usize),
    Language(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SlotTransform {
    Whole,
    FirstFrame,
    LastFrame,
    Frame,
    Time,
    Ratio,
    Range,
}

impl SlotTransform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::FirstFrame => "first_frame",
            Self::LastFrame => "last_frame",
            Self::Frame => "frame",
            Self::Time => "time",
            Self::Ratio => "ratio",
            Self::Range => "range",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompileMode {
    Execution,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SlotSource {
    Media {
        path: String,
        selector: Option<SelectorValue>,
    },
    TextOutput {
        node: SymbolId,
    },
    Marker {
        address: String,
    },
    PendingUpstream {
        node: SymbolId,
        display_name: String,
    },
}

impl SlotSource {
    pub fn identity(&self) -> String {
        match self {
            Self::Media { path, selector } => {
                let address = media_address(path);
                match selector {
                    Some(selector) => {
                        format!("{address}#{}", crate::contracts::selector_text(*selector))
                    }
                    None => address,
                }
            }
            Self::TextOutput { node } => format!("output:{node}"),
            Self::Marker { address } => format!("marker:{address}"),
            Self::PendingUpstream { node, .. } => format!("pending:{node}"),
        }
    }

    pub fn pending_upstream(&self) -> Option<(&SymbolId, &str)> {
        match self {
            Self::PendingUpstream { node, display_name } => Some((node, display_name.as_str())),
            Self::Media { .. } | Self::TextOutput { .. } | Self::Marker { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CandidateSlot {
    pub(crate) role: InputRole,
    pub(crate) source: SlotSource,
    pub(crate) transform: SlotTransform,
    pub(crate) required: bool,
    pub(crate) implicit: bool,
    pub(crate) priority: u32,
    pub(crate) group: u32,
}

impl CandidateSlot {
    pub fn role(&self) -> InputRole {
        self.role
    }

    pub fn source(&self) -> &SlotSource {
        &self.source
    }

    pub fn transform(&self) -> SlotTransform {
        self.transform
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn implicit(&self) -> bool {
        self.implicit
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BoundSlot {
    pub(crate) index: usize,
    pub(crate) role: InputRole,
    pub(crate) source: SlotSource,
    pub(crate) transform: SlotTransform,
    pub(crate) required: bool,
    pub(crate) digest: Option<String>,
}

impl BoundSlot {
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn role(&self) -> InputRole {
        self.role
    }

    pub fn source(&self) -> &SlotSource {
        &self.source
    }

    pub fn transform(&self) -> SlotTransform {
        self.transform
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn digest(&self) -> Option<&str> {
        self.digest.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParameterEffect {
    pub(crate) name: String,
    pub(crate) value: String,
}

impl ParameterEffect {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectFragment {
    Text(String),
    DocumentBody { address: String },
    Slot(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceEffect {
    pub(crate) fragments: Vec<EffectFragment>,
    pub(crate) slots: Vec<CandidateSlot>,
    pub(crate) parameters: Vec<ParameterEffect>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) groups: u32,
}

impl ReferenceEffect {
    pub fn fragments(&self) -> &[EffectFragment] {
        &self.fragments
    }

    pub fn slots(&self) -> &[CandidateSlot] {
        &self.slots
    }

    pub fn parameters(&self) -> &[ParameterEffect] {
        &self.parameters
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    fn push_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.fragments.push(EffectFragment::Text(text));
        }
    }

    fn push_slot(&mut self, slot: CandidateSlot) {
        self.push_group(vec![slot]);
    }

    fn push_group(&mut self, mut slots: Vec<CandidateSlot>) {
        if slots.is_empty() {
            return;
        }
        let group = self.groups;
        self.groups += 1;
        for slot in &mut slots {
            slot.group = group;
        }
        self.fragments.push(EffectFragment::Slot(group as usize));
        self.slots.extend(slots);
    }

    fn push_diagnostic(&mut self, code: DiagnosticCode, severity: Severity, expected: &str) {
        self.push_diagnostic_detail(code, severity, None, Some(expected));
    }

    fn push_character_name_warning(&mut self, target: &ResolvedTarget) {
        self.diagnostics.push(expanded_character_name_warning(
            target,
            target.display_name(),
            0..0,
            "",
        ));
    }

    fn push_long_style_default(&mut self, target: &ResolvedTarget) {
        let length = target.description().unwrap_or_default().chars().count();
        if target.entity_kind() == Some(EntityKind::Style)
            && target.category() == SymbolCategory::Entity
            && length > STYLE_DEFAULT_MAX_CHARS
        {
            self.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::STYLE_DEFAULT_LONG,
                    Severity::Info,
                    0..0,
                    String::new(),
                )
                .with_field(target.address().to_owned())
                .with_value(length.to_string())
                .with_related(definition_location(target)),
            );
        }
    }

    fn push_diagnostic_detail(
        &mut self,
        code: DiagnosticCode,
        severity: Severity,
        field: Option<&str>,
        expected: Option<&str>,
    ) {
        let mut diagnostic = Diagnostic::new(code, severity, 0..0, String::new());
        if let Some(field) = field {
            diagnostic = diagnostic.with_field(field.to_owned());
        }
        if let Some(expected) = expected {
            diagnostic = diagnostic.with_expected(expected.to_owned());
        }
        self.diagnostics.push(diagnostic);
    }
}

fn definition_location(target: &ResolvedTarget) -> RelatedLocation {
    let definition = target.definition();
    RelatedLocation::in_file(
        definition.path().to_owned(),
        definition.range().clone(),
        definition.revision().to_owned(),
    )
}

fn expanded_character_name_warning(
    target: &ResolvedTarget,
    name: &str,
    range: Range<usize>,
    revision: &str,
) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::PROMPT_CHARACTER_NAME,
        Severity::Warning,
        range,
        revision.to_owned(),
    )
    .with_value(name.to_owned())
    .with_field(target.address().to_owned())
    .with_related(definition_location(target))
}

fn media_transform(
    role: InputRole,
    selector: Option<SelectorValue>,
    media: &ResolvedMedia,
) -> SlotTransform {
    media_transform_for(role, selector, media.media_type())
}

fn media_transform_for(
    role: InputRole,
    selector: Option<SelectorValue>,
    media_type: MediaType,
) -> SlotTransform {
    match (role, selector, media_type) {
        (InputRole::FirstFrame, None, MediaType::Video) => SlotTransform::FirstFrame,
        (InputRole::LastFrame, None, MediaType::Video) => SlotTransform::LastFrame,
        (
            InputRole::ReferenceImage
            | InputRole::StyleReference
            | InputRole::InpaintMask
            | InputRole::ControlDepth
            | InputRole::ControlPose
            | InputRole::Attachment,
            None,
            MediaType::Video,
        ) => SlotTransform::FirstFrame,
        _ => transform_for_type(selector, media_type),
    }
}

fn media_candidate(
    role: InputRole,
    media: &ResolvedMedia,
    transform: SlotTransform,
    required: bool,
    implicit: bool,
    priority: u32,
) -> CandidateSlot {
    CandidateSlot {
        role,
        source: SlotSource::Media {
            path: media.path().to_owned(),
            selector: media.selector(),
        },
        transform,
        required,
        implicit,
        priority,
        group: 0,
    }
}

fn marker_candidate(
    role: InputRole,
    address: &str,
    transform: SlotTransform,
    priority: u32,
) -> CandidateSlot {
    CandidateSlot {
        role,
        source: SlotSource::Marker {
            address: address.to_owned(),
        },
        transform,
        required: false,
        implicit: true,
        priority,
        group: 0,
    }
}

fn transform_for_type(selector: Option<SelectorValue>, media_type: MediaType) -> SlotTransform {
    match selector {
        Some(SelectorValue::First) => SlotTransform::FirstFrame,
        Some(SelectorValue::Last) => SlotTransform::LastFrame,
        Some(SelectorValue::Time(_)) => SlotTransform::Time,
        Some(SelectorValue::Frame(_)) => SlotTransform::Frame,
        Some(SelectorValue::Ratio(_)) => SlotTransform::Ratio,
        Some(SelectorValue::Image) => {
            if media_type.is_video() {
                SlotTransform::FirstFrame
            } else {
                SlotTransform::Whole
            }
        }
        Some(
            SelectorValue::Name
            | SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Output
            | SelectorValue::Unknown,
        )
        | None => SlotTransform::Whole,
    }
}

fn role_for_media(
    consumer: &Consumer,
    media: &ResolvedMedia,
    selector: Option<SelectorValue>,
    model: &ModelSchema,
) -> Option<InputRole> {
    role_for_media_type(
        consumer,
        media.media_type(),
        selector.or_else(|| media.selector()),
        model,
    )
}

fn role_for_media_type(
    consumer: &Consumer,
    media_type: MediaType,
    selector: Option<SelectorValue>,
    model: &ModelSchema,
) -> Option<InputRole> {
    match consumer {
        Consumer::ImagePrompt => {
            if media_type.is_image() || media_type.is_video() {
                Some(InputRole::ReferenceImage)
            } else {
                None
            }
        }
        Consumer::VideoPrompt => {
            let frame_selected = selector.is_some_and(|selector| {
                selector == SelectorValue::Image || selector_is_frame(selector)
            });
            if media_type.is_video() {
                if frame_selected {
                    Some(InputRole::ReferenceImage)
                } else {
                    Some(InputRole::ReferenceVideo)
                }
            } else if media_type.is_audio() {
                Some(InputRole::LipSyncAudio)
            } else if media_type.is_image() {
                Some(InputRole::ReferenceImage)
            } else {
                None
            }
        }
        Consumer::AudioPrompt(_) => match media_type {
            MediaType::Audio => Some(InputRole::AudioReference),
            MediaType::Image | MediaType::Video | MediaType::Other => None,
        },
        Consumer::TextPrompt(policy) => {
            if policy.vision() && model.vision() && (media_type.is_image() || media_type.is_video())
            {
                Some(InputRole::ReferenceImage)
            } else {
                None
            }
        }
        Consumer::Input(role) => Some(*role),
        Consumer::ExpandedDocument
        | Consumer::EntityDescription
        | Consumer::Chat
        | Consumer::Display => None,
    }
}

const IMPLICIT_STYLE_SLOT_PRIORITY: u32 = 1;
const IMPLICIT_REFERENCE_PRIORITY: u32 = 2;
const IMPLICIT_STYLE_FALLBACK_PRIORITY: u32 = 10;

fn is_visual_prompt(consumer: &Consumer) -> bool {
    match consumer {
        Consumer::ImagePrompt | Consumer::VideoPrompt => true,
        Consumer::AudioPrompt(_)
        | Consumer::TextPrompt(_)
        | Consumer::Input(_)
        | Consumer::ExpandedDocument
        | Consumer::EntityDescription
        | Consumer::Chat
        | Consumer::Display => false,
    }
}

fn style_aware_role(
    role: InputRole,
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
) -> InputRole {
    if role == InputRole::ReferenceImage
        && target.entity_kind() == Some(EntityKind::Style)
        && is_visual_prompt(consumer)
        && model.style_slots() > 0
        && model.accepts(InputRole::StyleReference)
    {
        InputRole::StyleReference
    } else {
        role
    }
}

fn implicit_media_priority(role: InputRole, target: &ResolvedTarget) -> u32 {
    if role == InputRole::StyleReference {
        IMPLICIT_STYLE_SLOT_PRIORITY
    } else if role == InputRole::ReferenceImage && target.entity_kind() == Some(EntityKind::Style) {
        IMPLICIT_STYLE_FALLBACK_PRIORITY
    } else {
        IMPLICIT_REFERENCE_PRIORITY
    }
}

fn implicit_media_allowed(consumer: &Consumer, model: &ModelSchema) -> bool {
    match consumer {
        Consumer::TextPrompt(policy) => policy.vision() && model.vision(),
        Consumer::ImagePrompt
        | Consumer::VideoPrompt
        | Consumer::AudioPrompt(_)
        | Consumer::Input(_)
        | Consumer::ExpandedDocument
        | Consumer::EntityDescription
        | Consumer::Chat
        | Consumer::Display => true,
    }
}

fn media_type_name(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image",
        MediaType::Video => "video",
        MediaType::Audio => "audio",
        MediaType::Other => "file",
    }
}

fn generation_media_type(kind: GenerationKind) -> Option<MediaType> {
    match kind {
        GenerationKind::Image => Some(MediaType::Image),
        GenerationKind::Video => Some(MediaType::Video),
        GenerationKind::Audio => Some(MediaType::Audio),
        GenerationKind::Text => None,
    }
}

fn pending_severity(mode: CompileMode) -> Severity {
    match mode {
        CompileMode::Execution => Severity::Error,
        CompileMode::Preview => Severity::Warning,
    }
}

fn role_capacity(model: &ModelSchema, role: InputRole) -> bool {
    role_fits(&SlotCounts::default(), model, role)
}

fn pending_transform(
    role: InputRole,
    selector: Option<SelectorValue>,
    media_type: Option<MediaType>,
) -> SlotTransform {
    match media_type {
        Some(media_type) => media_transform_for(role, selector, media_type),
        None => transform_for_type(selector, MediaType::Other),
    }
}

fn pending_candidate(
    role: InputRole,
    target: &ResolvedTarget,
    transform: SlotTransform,
    required: bool,
    implicit: bool,
    priority: u32,
) -> Option<CandidateSlot> {
    let node = target.source_symbol()?.clone();
    Some(CandidateSlot {
        role,
        source: SlotSource::PendingUpstream {
            node,
            display_name: target.display_name().to_owned(),
        },
        transform,
        required,
        implicit,
        priority,
        group: 0,
    })
}

fn pending_generation_candidates(
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
    kind: GenerationKind,
) -> Vec<CandidateSlot> {
    let Some(media_type) = generation_media_type(kind) else {
        return Vec::new();
    };
    let candidate = |role: InputRole, transform: SlotTransform, priority: u32| {
        pending_candidate(role, target, transform, false, true, priority)
    };
    match kind {
        GenerationKind::Image => {
            if !implicit_media_allowed(consumer, model) {
                return Vec::new();
            }
            role_for_media_type(consumer, media_type, None, model)
                .and_then(|role| candidate(role, media_transform_for(role, None, media_type), 2))
                .into_iter()
                .collect()
        }
        GenerationKind::Video => {
            if !implicit_media_allowed(consumer, model) {
                return Vec::new();
            }
            if matches!(consumer, Consumer::VideoPrompt) {
                [
                    candidate(InputRole::ReferenceVideo, SlotTransform::Whole, 0),
                    candidate(InputRole::ReferenceImage, SlotTransform::FirstFrame, 1),
                ]
                .into_iter()
                .flatten()
                .collect()
            } else {
                role_for_media_type(consumer, media_type, None, model)
                    .and_then(|role| candidate(role, SlotTransform::FirstFrame, 2))
                    .into_iter()
                    .collect()
            }
        }
        GenerationKind::Audio => match consumer {
            Consumer::VideoPrompt => candidate(InputRole::LipSyncAudio, SlotTransform::Whole, 0)
                .into_iter()
                .collect(),
            Consumer::AudioPrompt(_) => {
                candidate(InputRole::AudioReference, SlotTransform::Whole, 0)
                    .into_iter()
                    .collect()
            }
            Consumer::ImagePrompt
            | Consumer::TextPrompt(_)
            | Consumer::Input(_)
            | Consumer::ExpandedDocument
            | Consumer::EntityDescription
            | Consumer::Chat
            | Consumer::Display => Vec::new(),
        },
        GenerationKind::Text => Vec::new(),
    }
}

fn pending_media_effect(
    effect: &mut ReferenceEffect,
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
    mode: CompileMode,
    kind: GenerationKind,
) -> bool {
    let candidates = pending_generation_candidates(target, consumer, model, kind);
    push_pending_candidates(effect, target, model, mode, candidates)
}

fn push_pending_candidates(
    effect: &mut ReferenceEffect,
    target: &ResolvedTarget,
    model: &ModelSchema,
    mode: CompileMode,
    candidates: Vec<CandidateSlot>,
) -> bool {
    let Some(expected) = candidates
        .iter()
        .find(|candidate| role_capacity(model, candidate.role))
    else {
        effect.push_diagnostic(
            DiagnosticCode::IMPLICIT_SLOT_DROPPED,
            Severity::Warning,
            "an available output",
        );
        return false;
    };
    effect.push_diagnostic_detail(
        DiagnosticCode::UPSTREAM_OUTPUT_PENDING,
        pending_severity(mode),
        Some(target.display_name()),
        Some(expected.role.as_str()),
    );
    let accepted = candidates
        .into_iter()
        .filter(|candidate| role_capacity(model, candidate.role))
        .collect::<Vec<_>>();
    if mode == CompileMode::Preview && !accepted.is_empty() {
        effect.push_group(accepted);
        true
    } else {
        false
    }
}

fn media_generation_effect(
    effect: &mut ReferenceEffect,
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
    mode: CompileMode,
    kind: GenerationKind,
) -> bool {
    match kind {
        GenerationKind::Image => {
            if !implicit_media_allowed(consumer, model) {
                return false;
            }
            match target.media() {
                Some(media) => match role_for_media(consumer, media, None, model) {
                    Some(role) => {
                        let accepted = role_capacity(model, role);
                        effect.push_slot(media_candidate(
                            role,
                            media,
                            media_transform(role, None, media),
                            false,
                            true,
                            2,
                        ));
                        accepted
                    }
                    None => {
                        effect.push_diagnostic(
                            DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                            Severity::Warning,
                            "a slot that accepts an image",
                        );
                        false
                    }
                },
                None => pending_media_effect(effect, target, consumer, model, mode, kind),
            }
        }
        GenerationKind::Video => {
            if !implicit_media_allowed(consumer, model) {
                return false;
            }
            match target.media() {
                Some(media) => {
                    let mut candidates = Vec::new();
                    let image_fallback = macos_first_frame(media);
                    if matches!(consumer, Consumer::VideoPrompt) {
                        candidates.push(media_candidate(
                            InputRole::ReferenceVideo,
                            media,
                            SlotTransform::Whole,
                            false,
                            true,
                            0,
                        ));
                        candidates.push(media_candidate(
                            InputRole::ReferenceImage,
                            &image_fallback,
                            SlotTransform::FirstFrame,
                            false,
                            true,
                            1,
                        ));
                    } else if let Some(role) = role_for_media(consumer, media, None, model) {
                        candidates.push(media_candidate(
                            role,
                            &image_fallback,
                            SlotTransform::FirstFrame,
                            false,
                            true,
                            2,
                        ));
                    }
                    let accepted = candidates
                        .iter()
                        .any(|candidate| role_capacity(model, candidate.role));
                    effect.push_group(candidates);
                    accepted
                }
                None => pending_media_effect(effect, target, consumer, model, mode, kind),
            }
        }
        GenerationKind::Audio => {
            let role = match consumer {
                Consumer::VideoPrompt => Some(InputRole::LipSyncAudio),
                Consumer::AudioPrompt(_) => Some(InputRole::AudioReference),
                Consumer::ImagePrompt
                | Consumer::TextPrompt(_)
                | Consumer::Input(_)
                | Consumer::ExpandedDocument
                | Consumer::EntityDescription
                | Consumer::Chat
                | Consumer::Display => None,
            };
            let Some(role) = role else {
                return false;
            };
            match target.media() {
                Some(media) => {
                    let accepted = role_capacity(model, role);
                    effect.push_slot(media_candidate(
                        role,
                        media,
                        SlotTransform::Whole,
                        false,
                        true,
                        0,
                    ));
                    accepted
                }
                None => pending_media_effect(effect, target, consumer, model, mode, kind),
            }
        }
        GenerationKind::Text => false,
    }
}

fn description_or_name(target: &ResolvedTarget) -> String {
    let description = target.description().unwrap_or_default();
    if description.is_empty() {
        target.display_name().to_owned()
    } else {
        description.to_owned()
    }
}

fn preferred_english_anchor<'a>(
    target: &'a ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
) -> Option<&'a str> {
    if model.prefer_english_anchor() && matches!(consumer, Consumer::VideoPrompt) {
        target.anchor_en()
    } else {
        None
    }
}

fn append_visual_text(
    effect: &mut ReferenceEffect,
    target: &ResolvedTarget,
    english_anchor: Option<&str>,
    marker_expected: bool,
) {
    if let Some(anchor) = english_anchor {
        effect.push_text(anchor);
        return;
    }
    let description = target.description().unwrap_or_default();
    if !description.is_empty() {
        effect.push_text(description.to_owned());
    } else if !marker_expected {
        effect.push_text(target.display_name().to_owned());
        effect.push_character_name_warning(target);
    }
}

fn character_visual_marker_expected(
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
    suppress_implicit_visual: bool,
) -> bool {
    if !implicit_media_allowed(consumer, model) {
        return false;
    }
    let Some(media) = target.media() else {
        return false;
    };
    if suppress_implicit_visual && !media.media_type().is_audio() {
        return false;
    }
    if !model.prompt_markers(media.media_type()) {
        return false;
    }
    let role = if media.media_type().is_audio() {
        if matches!(consumer, Consumer::VideoPrompt) {
            Some(InputRole::AudioReference)
        } else {
            None
        }
    } else {
        Some(InputRole::ReferenceImage)
    };
    role.is_some_and(|role| model.accepts(role) && role_capacity(model, role))
}

fn entity_text(
    target: &ResolvedTarget,
    consumer: &Consumer,
    character_names: &[String],
) -> String {
    let name = target.display_name();
    let description = target.description().unwrap_or_default();
    if description.is_empty() {
        return name.to_owned();
    }
    let name_hidden = is_visual_prompt(consumer)
        && match target.entity_kind() {
            Some(EntityKind::Location) => true,
            Some(EntityKind::Prop) => {
                !character_names_in_display_name(target, character_names).is_empty()
            }
            Some(
                EntityKind::Character | EntityKind::Style | EntityKind::Voice | EntityKind::Other,
            )
            | None => false,
        };
    if name_hidden {
        description.to_owned()
    } else if target.entity_kind() == Some(EntityKind::Style) {
        format!("style: {description}")
    } else {
        format!("{name}: {description}")
    }
}

pub(crate) fn field_text(target: &ResolvedTarget, selector: SelectorValue) -> Option<String> {
    match selector {
        SelectorValue::Name => Some(target.display_name().to_owned()),
        SelectorValue::Summary => Some(target.summary().unwrap_or_default().to_owned()),
        SelectorValue::Desc => Some(target.description().unwrap_or_default().to_owned()),
        SelectorValue::Anchor => Some(
            target
                .anchor_en()
                .or_else(|| target.description())
                .unwrap_or_default()
                .to_owned(),
        ),
        SelectorValue::Output => target.output_text().map(str::to_owned),
        SelectorValue::Image
        | SelectorValue::First
        | SelectorValue::Last
        | SelectorValue::Time(_)
        | SelectorValue::Frame(_)
        | SelectorValue::Ratio(_)
        | SelectorValue::Unknown => None,
    }
}

fn push_field_text(
    effect: &mut ReferenceEffect,
    target: &ResolvedTarget,
    selector: SelectorValue,
) -> bool {
    let Some(text) = field_text(target, selector) else {
        return false;
    };
    effect.push_text(text);
    if selector == SelectorValue::Anchor && target.anchor_en().is_none() {
        effect.push_diagnostic_detail(
            DiagnosticCode::ANCHOR_MISSING,
            Severity::Warning,
            Some(target.display_name()),
            Some("<anchor lang=\"en\"> on the selected variant"),
        );
    }
    true
}

fn chat_card(target: &ResolvedTarget) -> String {
    let mut card = format!(
        "{} ({}, {})",
        target.display_name(),
        target.address(),
        target.category().as_str()
    );
    if let Some(summary) = target.summary().filter(|summary| !summary.is_empty()) {
        card.push_str(": ");
        card.extend(summary.chars().take(160));
    } else if let Some(description) = target
        .description()
        .filter(|description| !description.is_empty())
    {
        card.push_str(": ");
        card.extend(description.chars().take(160));
    }
    card
}

fn input_effect(
    target: &ResolvedTarget,
    selector: Option<SelectorValue>,
    role: InputRole,
    model: &ModelSchema,
    mode: CompileMode,
) -> ReferenceEffect {
    let mut effect = ReferenceEffect::default();
    if role == InputRole::SystemContext {
        if let Some(selector) = selector
            && push_field_text(&mut effect, target, selector)
        {
            return effect;
        }
        if matches!(
            target.category(),
            SymbolCategory::Document | SymbolCategory::Section
        ) {
            effect.fragments.push(EffectFragment::DocumentBody {
                address: target.address().to_owned(),
            });
            return effect;
        }
        if let Some(output) = target.output_text() {
            effect.push_text(output);
            return effect;
        }
        effect.push_text(target.display_name());
        return effect;
    }
    if !model.accepts(role) {
        effect.push_diagnostic_detail(
            DiagnosticCode::UNSUPPORTED_INPUT_ROLE,
            Severity::Error,
            Some(role.as_str()),
            None,
        );
        return effect;
    }
    let required_type = role.media_type();
    let Some(media) = target.media() else {
        match target.category() {
            SymbolCategory::GenerationNode => {
                let media_type = target.generation_kind().and_then(generation_media_type);
                let transform = pending_transform(role, selector, media_type);
                let frame_transform = matches!(
                    transform,
                    SlotTransform::FirstFrame
                        | SlotTransform::LastFrame
                        | SlotTransform::Time
                        | SlotTransform::Frame
                        | SlotTransform::Ratio
                );
                let compatible = match required_type {
                    None => true,
                    Some(MediaType::Image) => {
                        media_type.is_some_and(|value| value.is_image() || value.is_video())
                    }
                    Some(MediaType::Video) => {
                        media_type.is_some_and(MediaType::is_video) && !frame_transform
                    }
                    Some(MediaType::Audio) => media_type.is_some_and(MediaType::is_audio),
                    Some(MediaType::Other) => false,
                };
                if compatible {
                    effect.push_diagnostic_detail(
                        DiagnosticCode::UPSTREAM_OUTPUT_PENDING,
                        pending_severity(mode),
                        Some(target.display_name()),
                        Some(role.as_str()),
                    );
                    if mode == CompileMode::Preview
                        && let Some(candidate) =
                            pending_candidate(role, target, transform, true, false, 0)
                    {
                        effect.push_slot(candidate);
                    }
                } else {
                    effect.push_diagnostic_detail(
                        DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA,
                        Severity::Error,
                        Some(role.as_str()),
                        required_type.map(media_type_name),
                    );
                }
            }
            SymbolCategory::Entity | SymbolCategory::Variant => effect.push_diagnostic_detail(
                DiagnosticCode::NO_VARIANT_MEDIA,
                Severity::Error,
                Some(target.display_name()),
                Some(role.as_str()),
            ),
            SymbolCategory::Project
            | SymbolCategory::Media
            | SymbolCategory::Document
            | SymbolCategory::Section
            | SymbolCategory::TimeMarker => effect.push_diagnostic_detail(
                DiagnosticCode::MISSING_OUTPUT,
                Severity::Error,
                Some(target.display_name()),
                Some(role.as_str()),
            ),
        }
        return effect;
    };
    if let Some(required_type) = required_type {
        let matches = match required_type {
            MediaType::Image => media.media_type().is_image() || media.media_type().is_video(),
            MediaType::Video => media.media_type().is_video(),
            MediaType::Audio => media.media_type().is_audio(),
            MediaType::Other => false,
        };
        if !matches {
            effect.push_diagnostic_detail(
                DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA,
                Severity::Error,
                Some(role.as_str()),
                Some(media_type_name(required_type)),
            );
            return effect;
        }
    }
    let transform = media_transform(role, selector, media);
    let frame_transform = matches!(
        transform,
        SlotTransform::FirstFrame
            | SlotTransform::LastFrame
            | SlotTransform::Time
            | SlotTransform::Frame
            | SlotTransform::Ratio
    );
    if required_type == Some(MediaType::Video) && frame_transform {
        effect.push_diagnostic_detail(
            DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA,
            Severity::Error,
            Some(role.as_str()),
            Some(media_type_name(MediaType::Video)),
        );
        return effect;
    }
    if required_type == Some(MediaType::Image) && transform == SlotTransform::Range {
        effect.push_diagnostic_detail(
            DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA,
            Severity::Error,
            Some(role.as_str()),
            Some(media_type_name(MediaType::Image)),
        );
        return effect;
    }
    effect.push_slot(media_candidate(role, media, transform, true, false, 0));
    if role == InputRole::ControlPose {
        effect.push_text(target.description().unwrap_or_default());
    }
    effect
}

pub fn reference_effect(
    target: &ResolvedTarget,
    form: &Target,
    consumer: Consumer,
    model: &ModelSchema,
) -> ReferenceEffect {
    reference_effect_with_mode(
        target,
        form,
        consumer,
        model,
        CompileMode::Execution,
        false,
        &[],
    )
}

fn reference_effect_with_mode(
    target: &ResolvedTarget,
    form: &Target,
    consumer: Consumer,
    model: &ModelSchema,
    mode: CompileMode,
    suppress_implicit_visual: bool,
    character_names: &[String],
) -> ReferenceEffect {
    let selector = form.selector().or_else(|| target.target().selector());
    let mut effect = ReferenceEffect::default();
    match consumer {
        Consumer::Display => {
            effect.push_text(target.display_path());
            return effect;
        }
        Consumer::ExpandedDocument => {
            effect.push_text(target.display_name());
            return effect;
        }
        Consumer::Chat => {
            effect.push_text(chat_card(target));
            if model.vision()
                && let Some(media) = target.media()
                && (media.media_type().is_image() || media.media_type().is_video())
            {
                effect.push_slot(media_candidate(
                    InputRole::ReferenceImage,
                    media,
                    media_transform(InputRole::ReferenceImage, None, media),
                    false,
                    true,
                    2,
                ));
            }
            return effect;
        }
        Consumer::EntityDescription => {
            if !matches!(
                target.category(),
                SymbolCategory::Entity | SymbolCategory::Variant
            ) {
                effect.push_diagnostic(
                    DiagnosticCode::new("project_model.ref.context_forbidden"),
                    Severity::Error,
                    "an entity or variant",
                );
                return effect;
            }
            match selector {
                None | Some(SelectorValue::Name) => effect.push_text(target.display_name()),
                Some(
                    SelectorValue::Summary
                    | SelectorValue::Desc
                    | SelectorValue::Anchor
                    | SelectorValue::Image
                    | SelectorValue::Output
                    | SelectorValue::First
                    | SelectorValue::Last
                    | SelectorValue::Time(_)
                    | SelectorValue::Frame(_)
                    | SelectorValue::Ratio(_)
                    | SelectorValue::Unknown,
                ) => effect.push_diagnostic(
                    DiagnosticCode::new("project_model.ref.context_forbidden"),
                    Severity::Error,
                    "#name",
                ),
            }
            return effect;
        }
        Consumer::Input(role) => return input_effect(target, selector, role, model, mode),
        Consumer::ImagePrompt
        | Consumer::VideoPrompt
        | Consumer::AudioPrompt(_)
        | Consumer::TextPrompt(_) => {}
    }
    if let Some(selector) = selector {
        if selector_is_text(selector) {
            push_field_text(&mut effect, target, selector);
            if selector == SelectorValue::Desc && is_visual_prompt(&consumer) {
                effect.push_long_style_default(target);
            }
            return effect;
        }
        if selector == SelectorValue::Output {
            if let Some(text) = target.output_text() {
                effect.push_text(text);
                return effect;
            }
            if let Some(media) = target.media() {
                match role_for_media(&consumer, media, None, model) {
                    Some(role) => {
                        effect.push_slot(media_candidate(
                            role,
                            media,
                            media_transform(role, None, media),
                            false,
                            true,
                            3,
                        ));
                    }
                    None => effect.push_diagnostic(
                        DiagnosticCode::new("project_model.ref.slot_unavailable"),
                        Severity::Error,
                        "a slot that accepts the output media",
                    ),
                }
                return effect;
            }
            effect.push_diagnostic(
                DiagnosticCode::MISSING_OUTPUT,
                Severity::Error,
                "an adopted output",
            );
            return effect;
        }
        if selector == SelectorValue::Image || selector_is_frame(selector) {
            let media_type = match target.media() {
                Some(media) => Some(media.media_type()),
                None => target.generation_kind().and_then(generation_media_type),
            };
            let Some(media_type) = media_type else {
                effect.push_diagnostic(
                    DiagnosticCode::new("project_model.ref.media_missing"),
                    Severity::Error,
                    "media for the selector",
                );
                return effect;
            };
            let Some(role) = role_for_media_type(&consumer, media_type, Some(selector), model)
                .map(|role| style_aware_role(role, target, &consumer, model))
            else {
                effect.push_diagnostic(
                    DiagnosticCode::new("project_model.ref.slot_unavailable"),
                    Severity::Error,
                    "a slot that accepts an extracted frame",
                );
                return effect;
            };
            let transform = transform_for_type(Some(selector), media_type);
            let priority = implicit_media_priority(role, target);
            match target.media() {
                Some(media) => {
                    effect.push_slot(media_candidate(
                        role,
                        media,
                        transform,
                        false,
                        true,
                        priority,
                    ));
                }
                None => {
                    let candidate =
                        pending_candidate(role, target, transform, false, true, priority);
                    let candidates = candidate.into_iter().collect();
                    push_pending_candidates(&mut effect, target, model, mode, candidates);
                }
            }
            return effect;
        }
    }
    match target.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => {
            if consumer.is_audio() {
                match target.entity_kind() {
                    Some(EntityKind::Character) => {
                        effect.push_text(target.display_name());
                        push_voice_slot(&mut effect, target, model);
                    }
                    Some(EntityKind::Voice) => {
                        effect.push_text(description_or_name(target));
                        push_voice_slot(&mut effect, target, model);
                    }
                    Some(EntityKind::Location) => {
                        effect.push_text(description_or_name(target));
                    }
                    Some(EntityKind::Style) => {
                        effect.push_text(entity_text(target, &consumer, character_names));
                    }
                    Some(EntityKind::Prop | EntityKind::Other) | None => {
                        effect.push_text(target.display_name());
                    }
                }
                return effect;
            }
            let character_visual = selector.is_none()
                && is_visual_prompt(&consumer)
                && target.entity_kind() == Some(EntityKind::Character);
            let english_anchor = preferred_english_anchor(target, &consumer, model);
            let text_after_marker = character_visual || english_anchor.is_some();
            if !text_after_marker {
                effect.push_text(entity_text(target, &consumer, character_names));
                if is_visual_prompt(&consumer) {
                    effect.push_long_style_default(target);
                }
            }
            if !implicit_media_allowed(&consumer, model) {
                if text_after_marker {
                    append_visual_text(&mut effect, target, english_anchor, false);
                }
                return effect;
            }
            if suppress_implicit_visual
                && selector.is_none()
                && target
                    .media()
                    .is_some_and(|media| !media.media_type().is_audio())
            {
                if text_after_marker {
                    append_visual_text(&mut effect, target, english_anchor, false);
                }
                return effect;
            }
            let marker_expected = character_visual
                && character_visual_marker_expected(
                    target,
                    &consumer,
                    model,
                    suppress_implicit_visual,
                );
            if let Some(media) = target.media() {
                let role = if media.media_type().is_audio() {
                    if matches!(consumer, Consumer::VideoPrompt) {
                        Some(InputRole::AudioReference)
                    } else {
                        None
                    }
                } else {
                    Some(style_aware_role(
                        InputRole::ReferenceImage,
                        target,
                        &consumer,
                        model,
                    ))
                };
                match role {
                    Some(role) if model.accepts(role) => {
                        effect.push_slot(media_candidate(
                            role,
                            media,
                            media_transform(role, None, media),
                            false,
                            true,
                            implicit_media_priority(role, target),
                        ));
                    }
                    Some(role) => effect.push_diagnostic(
                        DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                        Severity::Warning,
                        role.as_str(),
                    ),
                    None => {
                        if target.entity_kind() != Some(EntityKind::Voice) {
                            effect.push_diagnostic(
                                DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                                Severity::Warning,
                                "a media type the model accepts",
                            );
                        }
                    }
                }
            } else {
                effect.push_diagnostic(
                    DiagnosticCode::NO_VARIANT_MEDIA,
                    Severity::Info,
                    "media on the selected variant",
                );
            }
            if text_after_marker {
                append_visual_text(&mut effect, target, english_anchor, marker_expected);
            }
            effect
        }
        SymbolCategory::Document | SymbolCategory::Section => {
            effect.fragments.push(EffectFragment::DocumentBody {
                address: target.address().to_owned(),
            });
            effect
        }
        SymbolCategory::GenerationNode => match target.generation_kind() {
            Some(GenerationKind::Text) => {
                effect.push_text(target.display_name());
                match target.output_text() {
                    Some(output) => effect.push_text(output.to_owned()),
                    None => effect.push_diagnostic(
                        DiagnosticCode::MISSING_OUTPUT,
                        Severity::Error,
                        "an adopted text output",
                    ),
                }
                effect
            }
            Some(GenerationKind::Image) => {
                let slot_bound = media_generation_effect(
                    &mut effect,
                    target,
                    &consumer,
                    model,
                    mode,
                    GenerationKind::Image,
                );
                if !slot_bound {
                    effect.push_text(target.display_name());
                }
                effect
            }
            Some(GenerationKind::Video) => {
                let slot_bound = media_generation_effect(
                    &mut effect,
                    target,
                    &consumer,
                    model,
                    mode,
                    GenerationKind::Video,
                );
                if !slot_bound {
                    effect.push_text(target.display_name());
                }
                effect
            }
            Some(GenerationKind::Audio) => {
                let slot_bound = media_generation_effect(
                    &mut effect,
                    target,
                    &consumer,
                    model,
                    mode,
                    GenerationKind::Audio,
                );
                if !slot_bound {
                    effect.push_text(target.display_name());
                }
                effect
            }
            None => {
                effect.push_text(target.display_name());
                effect
            }
        },
        SymbolCategory::TimeMarker => {
            let Some(media) = target.media() else {
                effect.push_diagnostic(
                    DiagnosticCode::MISSING_OUTPUT,
                    Severity::Error,
                    "an adopted output for the marker",
                );
                return effect;
            };
            let point = matches!(target.marker_time(), Some(MarkerTime::Point(_)));
            let transform = if point {
                SlotTransform::Time
            } else {
                SlotTransform::Range
            };
            let role = match &consumer {
                Consumer::VideoPrompt => {
                    if media.media_type().is_audio() {
                        if point {
                            None
                        } else {
                            Some(InputRole::LipSyncAudio)
                        }
                    } else if point {
                        Some(InputRole::ReferenceImage)
                    } else {
                        Some(InputRole::ReferenceVideo)
                    }
                }
                Consumer::AudioPrompt(_) => {
                    if media.media_type().is_audio() && !point {
                        Some(InputRole::AudioReference)
                    } else {
                        None
                    }
                }
                Consumer::ImagePrompt => {
                    if media.media_type().is_video() && point {
                        Some(InputRole::ReferenceImage)
                    } else {
                        None
                    }
                }
                Consumer::TextPrompt(policy) => {
                    if policy.vision() && model.vision() && media.media_type().is_video() && point {
                        Some(InputRole::ReferenceImage)
                    } else {
                        None
                    }
                }
                Consumer::Input(_)
                | Consumer::ExpandedDocument
                | Consumer::EntityDescription
                | Consumer::Chat
                | Consumer::Display => None,
            };
            match role {
                Some(role) if model.accepts(role) => {
                    effect.push_slot(marker_candidate(role, target.address(), transform, 0));
                }
                Some(role) => effect.push_diagnostic(
                    DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                    Severity::Warning,
                    role.as_str(),
                ),
                None => {
                    if !matches!(consumer, Consumer::TextPrompt(_)) {
                        effect.push_diagnostic(
                            DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                            Severity::Warning,
                            "a marker the model can bind",
                        );
                    }
                }
            }
            effect
        }
        SymbolCategory::Media => {
            if implicit_media_allowed(&consumer, model)
                && let Some(media) = target.media()
            {
                match role_for_media(&consumer, media, selector, model)
                    .map(|role| style_aware_role(role, target, &consumer, model))
                {
                    Some(role) => {
                        let transform = media_transform(role, selector, media);
                        effect.push_slot(media_candidate(
                            role,
                            media,
                            transform,
                            false,
                            true,
                            implicit_media_priority(role, target),
                        ));
                    }
                    None => effect.push_diagnostic(
                        DiagnosticCode::new("project_model.ref.slot_unavailable"),
                        Severity::Error,
                        "a slot that accepts the media type",
                    ),
                }
            }
            effect
        }
        SymbolCategory::Project => {
            effect.push_text(target.display_name());
            effect
        }
    }
}

fn macos_first_frame(media: &ResolvedMedia) -> ResolvedMedia {
    let mut frame = media.clone();
    frame.selector = Some(SelectorValue::First);
    frame
}

fn push_voice_slot(effect: &mut ReferenceEffect, target: &ResolvedTarget, model: &ModelSchema) {
    let Some(media) = target.audio_media() else {
        effect.push_diagnostic(
            DiagnosticCode::NO_VARIANT_MEDIA,
            Severity::Info,
            "a voice sample on the selected variant",
        );
        return;
    };
    if !model.accepts(InputRole::VoiceReference) {
        effect.push_diagnostic(
            DiagnosticCode::IMPLICIT_SLOT_DROPPED,
            Severity::Warning,
            InputRole::VoiceReference.as_str(),
        );
        return;
    }
    effect.push_slot(media_candidate(
        InputRole::VoiceReference,
        media,
        SlotTransform::Whole,
        false,
        true,
        0,
    ));
    if let Some(parameter) = model.voice_parameter() {
        effect.parameters.push(ParameterEffect {
            name: parameter.to_owned(),
            value: "voice-reference".to_owned(),
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompileResult {
    Pending(Vec<MediaFactRequest>),
    Invalid(Vec<Diagnostic>),
    Ready(CompilePlan),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompilePlan {
    pub(crate) node: SymbolId,
    pub(crate) fingerprint: String,
    pub(crate) legacy_fingerprint: String,
    pub(crate) content_bound: bool,
    pub(crate) prompt: Vec<PromptPart>,
    pub(crate) rendered_prompt: Option<String>,
    pub(crate) slots: Vec<BoundSlot>,
    pub(crate) params: TypedParams,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

impl CompilePlan {
    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn legacy_fingerprint(&self) -> &str {
        &self.legacy_fingerprint
    }

    pub fn matches_recorded(&self, recorded: &str) -> bool {
        recorded == self.fingerprint.as_str() || recorded == self.legacy_fingerprint.as_str()
    }

    pub fn content_bound(&self) -> bool {
        self.content_bound
    }

    pub fn prompt(&self) -> &[PromptPart] {
        &self.prompt
    }

    pub fn rendered_prompt(&self) -> Option<&str> {
        self.rendered_prompt.as_deref()
    }

    pub fn with_rendered_prompt(mut self, rendered_prompt: impl Into<String>) -> Self {
        self.rendered_prompt = Some(rendered_prompt.into());
        self
    }

    pub fn slots(&self) -> &[BoundSlot] {
        &self.slots
    }

    pub fn ordered_image_slots(&self) -> Vec<&BoundSlot> {
        let mut slots = self
            .slots
            .iter()
            .filter(|slot| slot.role.media_type() == Some(MediaType::Image))
            .collect::<Vec<_>>();
        slots.sort_by_key(|slot| match slot.role {
            InputRole::FirstFrame => 0,
            InputRole::LastFrame => 1,
            _ => 2,
        });
        slots
    }

    pub fn params(&self) -> &TypedParams {
        &self.params
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn with_diagnostics(mut self, diagnostics: impl IntoIterator<Item = Diagnostic>) -> Self {
        self.diagnostics.extend(diagnostics);
        self
    }
}

#[derive(Clone, Debug)]
enum CompiledFragment {
    Text(String),
    Language(String),
    Slot(u32),
    SlotOrText(u32, String),
}

struct PendingGroup {
    candidates: Vec<CandidateSlot>,
    sequence: u32,
    required: bool,
}

#[derive(Default)]
struct SlotCollector {
    groups: BTreeMap<u32, PendingGroup>,
    next_group: u32,
}

impl SlotCollector {
    fn import(
        &mut self,
        effect: &ReferenceEffect,
        fragments: &[EffectFragment],
        sequence: u32,
        required: bool,
        prompt: &mut Vec<CompiledFragment>,
    ) {
        let mut by_local: BTreeMap<u32, Vec<CandidateSlot>> = BTreeMap::new();
        for slot in &effect.slots {
            by_local.entry(slot.group).or_default().push(slot.clone());
        }
        let mut seen = BTreeSet::new();
        for fragment in fragments {
            match fragment {
                EffectFragment::Text(text) => prompt.push(CompiledFragment::Text(text.clone())),
                EffectFragment::DocumentBody { address } => {
                    prompt.push(CompiledFragment::Text(address.clone()));
                }
                EffectFragment::Slot(local) => {
                    let local = u32::try_from(*local).unwrap_or(u32::MAX);
                    let Some(candidates) = by_local.get(&local) else {
                        continue;
                    };
                    seen.insert(local);
                    let group = self.insert_group(candidates.clone(), sequence, required);
                    prompt.push(CompiledFragment::Slot(group));
                }
            }
        }
        for (local, candidates) in by_local {
            if !seen.contains(&local) {
                self.insert_group(candidates, sequence, required);
            }
        }
    }

    fn insert_group(
        &mut self,
        candidates: Vec<CandidateSlot>,
        sequence: u32,
        required: bool,
    ) -> u32 {
        let group = self.next_group;
        self.next_group = self.next_group.saturating_add(1);
        self.groups.insert(
            group,
            PendingGroup {
                candidates,
                sequence,
                required,
            },
        );
        group
    }
}

#[derive(Default)]
struct SlotCounts {
    image: usize,
    video: usize,
    audio: usize,
    style: usize,
}

fn role_fits(counts: &SlotCounts, model: &ModelSchema, role: InputRole) -> bool {
    if !model.accepts(role) {
        return false;
    }
    match role {
        InputRole::StyleReference => counts.style < model.style_slots(),
        InputRole::VoiceReference
        | InputRole::AudioReference
        | InputRole::BackgroundAudio
        | InputRole::LipSyncAudio => counts.audio < model.audio_slots(),
        InputRole::ReferenceVideo => counts.video < model.video_slots(),
        InputRole::FirstFrame
        | InputRole::LastFrame
        | InputRole::ReferenceImage
        | InputRole::InpaintMask
        | InputRole::ControlDepth
        | InputRole::ControlPose
        | InputRole::Attachment
        | InputRole::SystemContext => counts.image < model.image_slots(),
        InputRole::Sequence => false,
    }
}

fn role_counts(counts: &mut SlotCounts, role: InputRole) {
    match role {
        InputRole::StyleReference => counts.style += 1,
        InputRole::VoiceReference
        | InputRole::AudioReference
        | InputRole::BackgroundAudio
        | InputRole::LipSyncAudio => counts.audio += 1,
        InputRole::ReferenceVideo => counts.video += 1,
        InputRole::FirstFrame
        | InputRole::LastFrame
        | InputRole::ReferenceImage
        | InputRole::InpaintMask
        | InputRole::ControlDepth
        | InputRole::ControlPose
        | InputRole::Attachment
        | InputRole::SystemContext => counts.image += 1,
        InputRole::Sequence => {}
    }
}

struct AssignedSlot {
    group: u32,
    candidate: CandidateSlot,
    sequence: u32,
    required: bool,
}

fn assign_slots(
    collector: &SlotCollector,
    model: &ModelSchema,
    diagnostics: &mut Vec<Diagnostic>,
    path: &str,
    revision: &str,
    definition: Range<usize>,
) -> (Vec<BoundSlot>, BTreeMap<u32, usize>) {
    let mut counts = SlotCounts::default();
    let mut assigned: Vec<AssignedSlot> = Vec::new();
    let mut explicit_roles: BTreeMap<InputRole, String> = BTreeMap::new();
    let mut required_groups = collector
        .groups
        .iter()
        .filter(|(_, group)| group.required)
        .map(|(id, group)| (*id, group))
        .collect::<Vec<_>>();
    required_groups.sort_by_key(|(_, group)| group.sequence);
    let already_assigned = |assigned: &[AssignedSlot], candidate: &CandidateSlot| {
        let identity = candidate.source.identity();
        assigned.iter().any(|existing| {
            existing.candidate.role == candidate.role
                && existing.candidate.source.identity() == identity
                && existing.candidate.transform == candidate.transform
        })
    };
    for (group_id, group) in required_groups {
        let mut chosen = None;
        for candidate in &group.candidates {
            if already_assigned(&assigned, candidate) {
                chosen = Some((candidate.clone(), true));
                break;
            }
            if role_fits(&counts, model, candidate.role) {
                chosen = Some((candidate.clone(), false));
                break;
            }
        }
        match chosen {
            Some((candidate, reused)) => {
                let identity = candidate.source.identity();
                let conflicting = candidate.role.is_single_value()
                    && explicit_roles
                        .get(&candidate.role)
                        .is_some_and(|existing| existing != &identity);
                if conflicting {
                    diagnostics.push(
                        Diagnostic::new(
                            DiagnosticCode::REQUIRED_SLOT_UNAVAILABLE,
                            Severity::Error,
                            definition.clone(),
                            revision.to_owned(),
                        )
                        .with_field("role")
                        .with_expected(candidate.role.as_str()),
                    );
                    continue;
                }
                explicit_roles.insert(candidate.role, identity);
                if !reused {
                    role_counts(&mut counts, candidate.role);
                }
                assigned.push(AssignedSlot {
                    group: group_id,
                    candidate,
                    sequence: group.sequence,
                    required: true,
                });
            }
            None => diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::REQUIRED_SLOT_UNAVAILABLE,
                    Severity::Error,
                    definition.clone(),
                    revision.to_owned(),
                )
                .with_field("slot")
                .with_expected(
                    group
                        .candidates
                        .first()
                        .map(|candidate| candidate.role.as_str())
                        .unwrap_or("a supported role"),
                )
                .with_related(RelatedLocation::in_file(
                    path.to_owned(),
                    definition.clone(),
                    revision.to_owned(),
                )),
            ),
        }
    }
    let mut implicit_groups = collector
        .groups
        .iter()
        .filter(|(_, group)| !group.required)
        .map(|(id, group)| (*id, group))
        .collect::<Vec<_>>();
    implicit_groups.sort_by_key(|(_, group)| {
        (
            group
                .candidates
                .first()
                .map(|candidate| candidate.priority)
                .unwrap_or(u32::MAX),
            group.sequence,
        )
    });
    for (group_id, group) in implicit_groups {
        let mut chosen = None;
        for candidate in &group.candidates {
            let identity = candidate.source.identity();
            if already_assigned(&assigned, candidate) {
                chosen = Some((candidate.clone(), identity, true));
                break;
            }
            let taken = candidate.role.is_single_value()
                && explicit_roles
                    .get(&candidate.role)
                    .is_some_and(|existing| existing != &identity);
            if !taken && role_fits(&counts, model, candidate.role) {
                chosen = Some((candidate.clone(), identity, false));
                break;
            }
        }
        match chosen {
            Some((candidate, identity, reused)) => {
                if !reused {
                    if candidate.role.is_single_value() {
                        explicit_roles.insert(candidate.role, identity);
                    }
                    role_counts(&mut counts, candidate.role);
                }
                assigned.push(AssignedSlot {
                    group: group_id,
                    candidate,
                    sequence: group.sequence,
                    required: false,
                });
            }
            None => diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::IMPLICIT_SLOT_DROPPED,
                    Severity::Warning,
                    definition.clone(),
                    revision.to_owned(),
                )
                .with_field("slot")
                .with_expected(
                    group
                        .candidates
                        .first()
                        .map(|candidate| candidate.role.as_str())
                        .unwrap_or("an available slot"),
                )
                .with_related(RelatedLocation::in_file(
                    path.to_owned(),
                    definition.clone(),
                    revision.to_owned(),
                )),
            ),
        }
    }
    assigned.sort_by_key(|slot| {
        (
            !slot.required,
            slot.candidate.role == InputRole::ReferenceImage
                && slot.candidate.priority >= IMPLICIT_STYLE_FALLBACK_PRIORITY,
            slot.sequence,
        )
    });
    let mut bound: Vec<BoundSlot> = Vec::new();
    let mut group_indexes: BTreeMap<u32, usize> = BTreeMap::new();
    for slot in assigned {
        let duplicate = bound.iter().position(|existing| {
            existing.role == slot.candidate.role
                && existing.source.identity() == slot.candidate.source.identity()
                && existing.transform == slot.candidate.transform
        });
        let index = match duplicate {
            Some(index) => index,
            None => {
                let index = bound.len();
                bound.push(BoundSlot {
                    index,
                    role: slot.candidate.role,
                    source: slot.candidate.source,
                    transform: slot.candidate.transform,
                    required: slot.required,
                    digest: None,
                });
                index
            }
        };
        group_indexes.insert(slot.group, index);
    }
    (bound, group_indexes)
}

fn prompt_parts(
    fragments: &[CompiledFragment],
    group_indexes: &BTreeMap<u32, usize>,
) -> Vec<PromptPart> {
    let mut parts = Vec::new();
    for fragment in fragments {
        match fragment {
            CompiledFragment::Text(text) => parts.push(PromptPart::Text(text.clone())),
            CompiledFragment::Language(language) => {
                parts.push(PromptPart::Language(language.clone()));
            }
            CompiledFragment::Slot(group) => {
                if let Some(index) = group_indexes.get(group) {
                    parts.push(PromptPart::Slot(*index));
                }
            }
            CompiledFragment::SlotOrText(group, text) => {
                parts.push(match group_indexes.get(group) {
                    Some(index) => PromptPart::Slot(*index),
                    None => PromptPart::Text(text.clone()),
                });
            }
        }
    }
    parts
}

fn first_slot_group(fragments: &[CompiledFragment]) -> Option<u32> {
    fragments.iter().find_map(|fragment| match fragment {
        CompiledFragment::Slot(group) => Some(*group),
        CompiledFragment::Text(_)
        | CompiledFragment::Language(_)
        | CompiledFragment::SlotOrText(..) => None,
    })
}

fn repeated_reference_fragment(
    target: &ResolvedTarget,
    consumer: &Consumer,
    model: &ModelSchema,
    first_group: Option<u32>,
    character_names: &[String],
) -> Option<CompiledFragment> {
    if let Some(anchor) = preferred_english_anchor(target, consumer, model) {
        return Some(CompiledFragment::Text(anchor.to_owned()));
    }
    let name = target.display_name().to_owned();
    if !is_visual_prompt(consumer) {
        return Some(CompiledFragment::Text(name));
    }
    let marker = first_group.filter(|_| {
        target
            .media()
            .is_some_and(|media| model.prompt_markers(media.media_type()))
    });
    let names_character = || !character_names_in_display_name(target, character_names).is_empty();
    match target.entity_kind() {
        Some(EntityKind::Character) => match marker {
            Some(group) => Some(CompiledFragment::Slot(group)),
            None => target
                .description()
                .unwrap_or_default()
                .is_empty()
                .then_some(CompiledFragment::Text(name)),
        },
        Some(EntityKind::Location) => match (marker, names_character()) {
            (Some(group), true) => Some(CompiledFragment::Slot(group)),
            (Some(group), false) => Some(CompiledFragment::SlotOrText(group, name)),
            (None, true) => None,
            (None, false) => Some(CompiledFragment::Text(name)),
        },
        Some(EntityKind::Prop) if names_character() => marker.map(CompiledFragment::Slot),
        Some(EntityKind::Prop | EntityKind::Style | EntityKind::Voice | EntityKind::Other)
        | None => Some(CompiledFragment::Text(name)),
    }
}

const STYLE_IMAGE_ANCHOR_HAN: &str = "（参考图仅提供色调与材质笔触）";
const STYLE_IMAGE_ANCHOR: &str = " (reference image supplies only palette, texture and finish)";

fn append_style_image_anchors(
    fragments: &mut [CompiledFragment],
    style_references: &[(usize, u32)],
    slots: &[BoundSlot],
    group_indexes: &BTreeMap<u32, usize>,
) {
    for (fragment, group) in style_references {
        let binds_reference_image = group_indexes
            .get(group)
            .and_then(|index| slots.get(*index))
            .is_some_and(|slot| slot.role == InputRole::ReferenceImage);
        if binds_reference_image
            && let Some(CompiledFragment::Text(text)) = fragments.get_mut(*fragment)
        {
            let anchor = if text.chars().any(is_han) {
                STYLE_IMAGE_ANCHOR_HAN
            } else {
                STYLE_IMAGE_ANCHOR
            };
            text.push_str(anchor);
        }
    }
}

const SLOT_TRANSFORM_VERSION: &str = "openflow.slot-transform.v1";

fn compile_fingerprints(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    mode: Option<AudioMode>,
    params: &TypedParams,
    parts: &[PromptPart],
    slots: &[BoundSlot],
) -> (String, String) {
    let mut legacy = blake3::Hasher::new();
    legacy.update(b"openflow.compile.v1");
    update_compile_fingerprint_header(&mut legacy, node, schema);
    update_hash(&mut legacy, schema.catalog_version());
    update_compile_fingerprint_body(&mut legacy, snapshot, mode, params, parts, slots);
    let mut current = blake3::Hasher::new();
    current.update(b"openflow.compile.v2");
    update_compile_fingerprint_header(&mut current, node, schema);
    update_hash(&mut current, schema.schema_digest());
    update_compile_fingerprint_body(&mut current, snapshot, mode, params, parts, slots);
    (
        current.finalize().to_hex().to_string(),
        legacy.finalize().to_hex().to_string(),
    )
}

fn update_compile_fingerprint_header(
    hasher: &mut blake3::Hasher,
    node: &SymbolId,
    schema: &ModelSchema,
) {
    update_hash(hasher, node.as_str());
    update_hash(hasher, schema.provider());
    update_hash(hasher, schema.model());
}

fn update_compile_fingerprint_body(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    mode: Option<AudioMode>,
    params: &TypedParams,
    parts: &[PromptPart],
    slots: &[BoundSlot],
) {
    hasher.update(b"section:mode");
    match mode {
        Some(mode) => {
            hasher.update(&[1]);
            update_hash(hasher, mode.as_str());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.update(b"section:params");
    hasher.update(&(params.iter().count() as u64).to_le_bytes());
    for (name, value) in params.iter() {
        update_hash(hasher, name);
        update_hash(hasher, value);
    }
    hasher.update(b"section:parts");
    hasher.update(&(parts.len() as u64).to_le_bytes());
    for part in parts {
        match part {
            PromptPart::Text(text) => {
                hasher.update(b"part:text");
                update_hash(hasher, text);
            }
            PromptPart::Language(language) => {
                hasher.update(b"part:language");
                update_hash(hasher, language);
            }
            PromptPart::Slot(index) => {
                hasher.update(b"part:slot");
                hasher.update(&(*index as u64).to_le_bytes());
            }
        }
    }
    hasher.update(b"section:slots");
    hasher.update(&(slots.len() as u64).to_le_bytes());
    for slot in slots {
        update_hash(hasher, slot.role.as_str());
        update_hash(hasher, SLOT_TRANSFORM_VERSION);
        update_hash(hasher, slot.transform.as_str());
        update_fingerprint_source(hasher, snapshot, slot);
    }
}

fn update_fingerprint_source(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    slot: &BoundSlot,
) {
    match &slot.source {
        SlotSource::Media { path, selector } => {
            match &slot.digest {
                Some(digest) => {
                    hasher.update(b"media-bytes");
                    update_hash(hasher, digest);
                }
                None => {
                    hasher.update(b"media-bytes-unavailable");
                    update_hash(hasher, path);
                }
            }
            hasher.update(b"media-selector");
            match selector {
                Some(selector) => {
                    hasher.update(&[1]);
                    update_hash(hasher, &selector_text(*selector));
                }
                None => {
                    hasher.update(&[0]);
                }
            }
        }
        SlotSource::TextOutput { node } => {
            hasher.update(b"text-output");
            update_hash(hasher, node.as_str());
            if let Some(output) = snapshot.text_outputs.get(&NodeKey::global(node.clone())) {
                hasher.update(&[1]);
                update_hash(hasher, output.body());
            } else {
                hasher.update(&[0]);
            }
        }
        SlotSource::Marker { address } => {
            hasher.update(b"marker");
            update_hash(hasher, address);
            if let Some(target) = Target::parse(address).ok()
                && let Ok(resolved) = resolve_internal(snapshot, &target)
                && let Some(time) = resolved.marker_time()
            {
                hasher.update(&[1]);
                update_marker_fingerprint(hasher, time);
            } else {
                hasher.update(&[0]);
            }
            if let Some(digest) = &slot.digest {
                hasher.update(b"marker-media-bytes");
                hasher.update(&[1]);
                update_hash(hasher, digest);
            } else {
                hasher.update(b"marker-media-bytes");
                hasher.update(&[0]);
            }
        }
        SlotSource::PendingUpstream { node, display_name } => {
            hasher.update(b"pending-upstream");
            update_hash(hasher, node.as_str());
            update_hash(hasher, display_name);
        }
    }
}

fn update_marker_fingerprint(hasher: &mut blake3::Hasher, time: &MarkerTime) {
    match time {
        MarkerTime::Point(point) => {
            hasher.update(b"marker-point");
            update_hash(hasher, &point.get().to_string());
        }
        MarkerTime::Interval { start, end } => {
            hasher.update(b"marker-interval");
            update_hash(hasher, &start.get().to_string());
            update_hash(hasher, &end.get().to_string());
        }
    }
}

fn slot_media_path(snapshot: &SemanticSnapshot, source: &SlotSource) -> Option<String> {
    match source {
        SlotSource::Media { path, .. } => Some(path.clone()),
        SlotSource::Marker { address } => {
            let target = Target::parse(address).ok()?;
            let resolved = resolve_internal(snapshot, &target).ok()?;
            resolved.media().map(|media| media.path().to_owned())
        }
        SlotSource::TextOutput { .. } | SlotSource::PendingUpstream { .. } => None,
    }
}

fn update_hash(hasher: &mut blake3::Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn is_creative_key(name: &str) -> bool {
    matches!(name, "aspect-ratio" | "resolution" | "fps" | "language")
}

fn is_structural_key(name: &str) -> bool {
    matches!(
        name,
        "provider" | "model" | "mode" | "vision" | "doc-glossary"
    )
}

fn boolean_param(params: &BTreeMap<String, String>, name: &str) -> bool {
    params.get(name).is_some_and(|value| value == "true")
}

fn unescape_xml_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let tail = &rest[index..];
        let named = [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&apos;", "'"),
        ]
        .iter()
        .find_map(|(pattern, value)| tail.strip_prefix(pattern).map(|rest| (value, rest)));
        if let Some((value, remaining)) = named {
            output.push_str(value);
            rest = remaining;
            continue;
        }
        if let Some((character, remaining)) = numeric_character_reference(tail) {
            output.push(character);
            rest = remaining;
            continue;
        }
        output.push('&');
        rest = &tail[1..];
    }
    output.push_str(rest);
    output
}

fn numeric_character_reference(text: &str) -> Option<(char, &str)> {
    let body = text.strip_prefix("&#")?;
    let (digits, radix) = match body.strip_prefix(['x', 'X']) {
        Some(hexadecimal) => (hexadecimal, 16),
        None => (body, 10),
    };
    let end = digits.find(';')?;
    let value_text = digits.get(..end)?;
    if value_text.is_empty() || value_text.len() > 8 {
        return None;
    }
    let value = u32::from_str_radix(value_text, radix).ok()?;
    let character = char::from_u32(value)?;
    Some((character, digits.get(end + 1..)?))
}

fn push_literal_prompt_ranges(
    literal_text: &str,
    prompt_ranges: &[Range<usize>],
    cursor: &mut usize,
    limit: usize,
    decode_xml: bool,
    fragments: &mut Vec<CompiledFragment>,
) {
    for range in prompt_ranges {
        if range.end <= *cursor {
            continue;
        }
        if range.start >= limit {
            break;
        }
        let start = range.start.max(*cursor);
        let end = range.end.min(limit);
        if start < end {
            fragments.push(CompiledFragment::Text(literal_prompt_text(
                literal_text,
                start..end,
                decode_xml,
            )));
            *cursor = end;
        }
    }
}

fn literal_prompt_text(text: &str, range: Range<usize>, decode_xml: bool) -> String {
    let slice = text.get(range).unwrap_or_default();
    let decoded = if decode_xml {
        unescape_xml_text(slice)
    } else {
        slice.to_owned()
    };
    decoded.replace("\\@{", "@{")
}

fn expand_effect_fragments(
    snapshot: &SemanticSnapshot,
    effect: &ReferenceEffect,
    glossary: &mut Vec<(String, String)>,
) -> Vec<EffectFragment> {
    effect
        .fragments()
        .iter()
        .map(|fragment| match fragment {
            EffectFragment::DocumentBody { address } => {
                EffectFragment::Text(expand_document_body(snapshot, address, glossary))
            }
            EffectFragment::Text(text) => EffectFragment::Text(text.clone()),
            EffectFragment::Slot(group) => EffectFragment::Slot(*group),
        })
        .collect()
}

fn expand_document_body(
    snapshot: &SemanticSnapshot,
    address: &str,
    glossary: &mut Vec<(String, String)>,
) -> String {
    let Some(row) = snapshot.row(address) else {
        return String::new();
    };
    let Some(text) = snapshot.text(row.file()) else {
        return String::new();
    };
    let body = row.section_body().cloned().unwrap_or(0..text.len());
    let start = body.start.min(text.len());
    let end = body.end.min(text.len());
    let Some(body_text) = text.get(start..end) else {
        return String::new();
    };
    let mut usages = snapshot
        .raw_usages
        .get(row.file())
        .map(|usages| {
            usages
                .iter()
                .filter(|usage| {
                    usage.origin == UsageOrigin::DocumentBody
                        && usage.range.start >= start
                        && usage.range.end <= end
                })
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    usages.sort_by_key(|usage| usage.range.start);
    let mut expanded = String::with_capacity(body_text.len());
    let mut cursor = start;
    for usage in usages {
        let usage_start = usage.range.start.max(start).min(end);
        let usage_end = usage.range.end.max(usage_start).min(end);
        if cursor < usage_start
            && let Some(between) = text.get(cursor..usage_start)
        {
            expanded.push_str(between);
        }
        match resolve_internal(snapshot, &usage.target) {
            Ok(resolved) => {
                expanded.push_str(resolved.display_name());
                if matches!(
                    resolved.category(),
                    SymbolCategory::Entity | SymbolCategory::Variant
                ) {
                    let entry = resolved
                        .description()
                        .filter(|description| !description.is_empty())
                        .map_or_else(
                            || resolved.display_name().to_owned(),
                            |description| format!("{}: {description}", resolved.display_name()),
                        );
                    if !glossary
                        .iter()
                        .any(|(existing, _)| existing == resolved.address())
                    {
                        glossary.push((resolved.address().to_owned(), entry));
                    }
                }
            }
            Err(_) => {
                if let Some(original) = text.get(usage.range.clone()) {
                    expanded.push_str(original);
                }
            }
        }
        cursor = usage_end;
    }
    if cursor < end
        && let Some(tail) = text.get(cursor..end)
    {
        expanded.push_str(tail);
    }
    strip_heading_anchors(&expanded)
}

fn strip_heading_anchors(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let trimmed = line
            .strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line);
        let newline = &line[trimmed.len()..];
        match trimmed.rfind(" {#") {
            Some(start) if trimmed.ends_with('}') => output.push_str(&trimmed[..start]),
            _ => output.push_str(trimmed),
        }
        output.push_str(newline);
    }
    output
}

fn validate_frame_media(
    snapshot: &SemanticSnapshot,
    facts: &MediaFacts,
    media: &ResolvedMedia,
    requests: &mut Vec<MediaFactRequest>,
    diagnostics: &mut Vec<Diagnostic>,
    range: Range<usize>,
    revision: &str,
) {
    let path = media.path();
    let entry = facts.get(path).or_else(|| snapshot.facts.get(path));
    if let Some(entry) = entry
        && let Some(error) = entry.error()
    {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::new("project_model.ref.media_missing"),
                Severity::Error,
                range,
                revision.to_owned(),
            )
            .with_field("media")
            .with_expected(error.as_str()),
        );
        return;
    }
    let Some(selector) = media.selector() else {
        return;
    };
    if !selector_is_frame(selector) || !media.media_type().is_video() {
        return;
    }
    let Some(entry) = entry else {
        let category = match selector {
            SelectorValue::Time(_) | SelectorValue::First | SelectorValue::Last => {
                MediaFactCategory::Duration
            }
            SelectorValue::Frame(_) => MediaFactCategory::FrameSchedule,
            SelectorValue::Ratio(_) => MediaFactCategory::Duration,
            SelectorValue::Name
            | SelectorValue::Summary
            | SelectorValue::Desc
            | SelectorValue::Anchor
            | SelectorValue::Image
            | SelectorValue::Output
            | SelectorValue::Unknown => MediaFactCategory::Duration,
        };
        let request = MediaFactRequest::new(path, "", category);
        if !requests
            .iter()
            .any(|existing| existing.path == request.path && existing.category == request.category)
        {
            requests.push(request);
        }
        return;
    };
    if let SelectorValue::Frame(frame) = selector {
        match entry.frame_times() {
            Some(frame_times) => {
                if usize::try_from(frame.get()).map_or(true, |index| index >= frame_times.len()) {
                    diagnostics.push(out_of_bounds(
                        range,
                        revision,
                        "a frame inside the timeline",
                    ));
                }
            }
            None => {
                let request = MediaFactRequest::new(path, "", MediaFactCategory::FrameSchedule);
                if !requests.iter().any(|existing| {
                    existing.path == request.path && existing.category == request.category
                }) {
                    requests.push(request);
                }
            }
        }
        return;
    }
    if let Some(duration) = entry.duration() {
        if duration.get() == 0 {
            diagnostics.push(out_of_bounds(range, revision, "a non-empty video timeline"));
            return;
        }
        if let SelectorValue::Time(time) = selector
            && time.get() >= duration.get()
        {
            diagnostics.push(out_of_bounds(
                range,
                revision,
                &format!("a time below {}ms", duration.get()),
            ));
        }
    } else {
        let request = MediaFactRequest::new(path, "", MediaFactCategory::Duration);
        if !requests
            .iter()
            .any(|existing| existing.path == request.path && existing.category == request.category)
        {
            requests.push(request);
        }
    }
}

fn out_of_bounds(range: Range<usize>, revision: &str, expected: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::new("project_model.ref.selector_out_of_bounds"),
        Severity::Error,
        range,
        revision.to_owned(),
    )
    .with_expected(expected.to_owned())
}

const MAX_CHARACTER_NAMES_CHECKED: usize = 512;

fn quoted_prompt_ranges(text: &str, literal_ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut quoted = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for range in literal_ranges {
        let Some(slice) = text.get(range.clone()) else {
            continue;
        };
        let mut previous = None;
        let mut characters = slice.char_indices().peekable();
        while let Some((offset, character)) = characters.next() {
            let next = characters.peek().map(|&(_, next)| next);
            if let Some((closer, start)) = open {
                let apostrophe = character == '\''
                    && previous.is_some_and(|previous: char| previous.is_ascii_alphanumeric())
                    && next.is_some_and(|next: char| next.is_ascii_alphanumeric());
                if character == closer && !apostrophe {
                    let end = range.start + offset;
                    if start < end {
                        quoted.push(start..end);
                    }
                    open = None;
                }
            } else {
                let closer = match character {
                    '“' => Some('”'),
                    '「' => Some('」'),
                    '『' => Some('』'),
                    '"' => Some('"'),
                    '\'' => {
                        if previous.is_some_and(|previous: char| previous.is_ascii_alphanumeric()) {
                            None
                        } else {
                            Some('\'')
                        }
                    }
                    _ => None,
                };
                if let Some(closer) = closer {
                    open = Some((closer, range.start + offset + character.len_utf8()));
                }
            }
            previous = Some(character);
        }
    }
    quoted
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|range| range.start < range.end);
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn range_overlaps(ranges: &[Range<usize>], start: usize, end: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= start);
    ranges
        .get(index)
        .is_some_and(|range| range.start < end)
}

fn range_inside_quotes(quoted: &[Range<usize>], range: &Range<usize>) -> bool {
    quoted
        .iter()
        .any(|quoted_range| quoted_range.start <= range.start && range.end <= quoted_range.end)
}

fn is_ascii_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn whole_name_boundary(text: &str, start: usize, end: usize, name: &str) -> bool {
    let left_bounded = name.chars().next().is_none_or(|character| {
        !is_ascii_word_character(character)
            || !text
                .get(..start)
                .and_then(|prefix| prefix.chars().next_back())
                .is_some_and(is_ascii_word_character)
    });
    let right_bounded = name.chars().next_back().is_none_or(|character| {
        !is_ascii_word_character(character)
            || !text
                .get(end..)
                .and_then(|suffix| suffix.chars().next())
                .is_some_and(is_ascii_word_character)
    });
    left_bounded && right_bounded
}

fn character_names_in_scope(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
) -> Vec<String> {
    let mut roots = BTreeSet::new();
    for row in snapshot.symbols() {
        if row.category() == SymbolCategory::Entity && row.members().is_empty() {
            roots.insert(row.root().clone());
        }
    }
    let mut names = BTreeSet::new();
    for root in roots {
        let Ok(row) = resolve_root_row(snapshot, scope, &root) else {
            continue;
        };
        if row.category() == SymbolCategory::Entity
            && row.entity_kind() == Some(EntityKind::Character)
        {
            names.extend(
                std::iter::once(row.display_name())
                    .chain(row.aliases().iter().map(String::as_str))
                    .filter(|name| name.chars().count() >= 2)
                    .map(str::to_owned),
            );
        }
    }
    names
        .into_iter()
        .take(MAX_CHARACTER_NAMES_CHECKED)
        .collect()
}

fn character_name_occurrences(
    text: &str,
    literal_ranges: &[Range<usize>],
    blocked: &[Range<usize>],
    name: &str,
) -> Vec<Range<usize>> {
    let mut occurrences = Vec::new();
    for literal_range in literal_ranges {
        let Some(slice) = text.get(literal_range.clone()) else {
            continue;
        };
        for (offset, _) in slice.match_indices(name) {
            let start = literal_range.start + offset;
            let end = start + name.len();
            if range_overlaps(blocked, start, end) {
                continue;
            }
            if !whole_name_boundary(text, start, end, name) {
                continue;
            }
            occurrences.push(start..end);
        }
    }
    occurrences
}

fn character_name_matches(
    text: &str,
    literal_ranges: &[Range<usize>],
    blocked: &[Range<usize>],
    names: &[String],
) -> Vec<(String, Range<usize>)> {
    let mut ordered: Vec<&String> = names.iter().collect();
    ordered.sort_by_key(|name| std::cmp::Reverse(name.chars().count()));
    let mut protected: Vec<Range<usize>> = Vec::new();
    let mut selected: BTreeMap<String, Range<usize>> = BTreeMap::new();
    let mut cursor = 0;
    while cursor < ordered.len() {
        let length = ordered[cursor].chars().count();
        let mut end = cursor;
        let mut group = Vec::new();
        while end < ordered.len() && ordered[end].chars().count() == length {
            let name = ordered[end].as_str();
            let occurrences = character_name_occurrences(text, literal_ranges, blocked, name);
            if let Some(range) = occurrences.iter().find(|range| {
                !protected
                    .iter()
                    .any(|outer| outer.start <= range.start && range.end <= outer.end)
            }) {
                selected.insert(name.to_owned(), range.clone());
            }
            group.push(occurrences);
            end += 1;
        }
        for occurrences in group {
            protected.extend(occurrences);
        }
        cursor = end;
    }
    selected.into_iter().collect()
}

fn character_names_in_display_name(
    target: &ResolvedTarget,
    character_names: &[String],
) -> Vec<String> {
    let name = target.display_name();
    character_name_matches(name, from_ref(&(0..name.len())), &[], character_names)
        .into_iter()
        .map(|(matched, _)| matched)
        .collect()
}

fn plain_character_name_warnings(
    text: &str,
    literal_ranges: &[Range<usize>],
    blocked: &[Range<usize>],
    names: &[String],
    revision: &str,
) -> Vec<Diagnostic> {
    character_name_matches(text, literal_ranges, blocked, names)
        .into_iter()
        .map(|(name, range)| {
            Diagnostic::new(
                DiagnosticCode::PROMPT_CHARACTER_NAME,
                Severity::Warning,
                range,
                revision.to_owned(),
            )
            .with_value(name)
        })
        .collect()
}

fn expanded_character_names(
    fragments: &[CompiledFragment],
    character_names: &[String],
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for fragment in fragments {
        if let CompiledFragment::Text(text) = fragment {
            let whole = 0..text.len();
            let quoted = quoted_prompt_ranges(text, from_ref(&whole));
            found.extend(
                character_name_matches(text, from_ref(&whole), &quoted, character_names)
                    .into_iter()
                    .map(|(name, _)| name),
            );
        }
    }
    found
}

pub fn compile(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &MediaFacts,
) -> CompileResult {
    compile_with_mode(snapshot, node, schema, facts, CompileMode::Execution)
}

pub fn compile_for_preview(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &MediaFacts,
) -> CompileResult {
    compile_with_mode(snapshot, node, schema, facts, CompileMode::Preview)
}

pub fn compile_prompt_for_preview(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &MediaFacts,
    prompt: &str,
) -> CompileResult {
    compile_with_prompt(
        snapshot,
        node,
        schema,
        facts,
        CompileMode::Preview,
        Some(prompt),
    )
}

fn record_explicit_visual_media(
    snapshot: &SemanticSnapshot,
    resolved: &ResolvedTarget,
    roots: &mut BTreeSet<SymbolId>,
    variants: &mut BTreeSet<(SymbolId, SymbolId)>,
) {
    if resolved.category() != SymbolCategory::Media {
        return;
    }
    let Some(media) = resolved.media() else {
        return;
    };
    if media.media_type().is_audio() {
        return;
    }
    let Some(root) = resolved.source_symbol() else {
        return;
    };
    let Some(root_row) = snapshot.row(root.as_str()) else {
        return;
    };
    if root_row.category() != SymbolCategory::Entity {
        return;
    }
    roots.insert(root.clone());
    if let Some(variant) = snapshot
        .row(resolved.address())
        .and_then(|row| row.members().first())
        .cloned()
    {
        variants.insert((root.clone(), variant));
    }
}

pub fn compile_with_mode(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &MediaFacts,
    compile_mode: CompileMode,
) -> CompileResult {
    compile_with_prompt(snapshot, node, schema, facts, compile_mode, None)
}

fn compile_with_prompt(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &MediaFacts,
    compile_mode: CompileMode,
    prompt_override: Option<&str>,
) -> CompileResult {
    let Some(row) = snapshot.row(node.as_str()) else {
        return CompileResult::Invalid(vec![
            Diagnostic::new(
                DiagnosticCode::new("project_model.ref.root_missing"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("node")
            .with_expected("a generation node"),
        ]);
    };
    if row.category() != SymbolCategory::GenerationNode {
        return CompileResult::Invalid(vec![
            Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                row.definition().clone(),
                row.revision().to_owned(),
            )
            .with_field("node")
            .with_expected("a generation node"),
        ]);
    }
    let revision = row.revision().to_owned();
    let path = row.file().to_owned();
    let definition = row.definition().clone();
    let file_diagnostics = snapshot.diagnostics(&path).to_vec();
    if file_diagnostics.iter().any(Diagnostic::has_error) {
        return CompileResult::Invalid(file_diagnostics);
    }
    let mut diagnostics = Vec::new();
    let kind = row.generation_kind().unwrap_or(GenerationKind::Text);
    let source_params = row.generation_params();
    let mut values = source_params
        .map(|params| {
            params
                .attributes()
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let mut inherited = BTreeSet::new();
    let provider = source_params
        .and_then(|params| params.provider())
        .unwrap_or_else(|| schema.provider());
    let model = source_params
        .and_then(|params| params.model())
        .unwrap_or_else(|| schema.model());
    let title_card_literal = provider == "openflow-local" && model == "title-card";
    if provider != schema.provider() || model != schema.model() {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("model")
            .with_expected(format!("{} / {}", schema.provider(), schema.model())),
        );
    }
    values.insert("provider".to_owned(), provider.to_owned());
    values.insert("model".to_owned(), model.to_owned());
    let defaults = snapshot.creative_defaults();
    let creative_defaults = [
        ("aspect-ratio", defaults.aspect_ratio().to_owned()),
        ("resolution", defaults.resolution().to_owned()),
        ("fps", defaults.fps().to_string()),
        ("language", defaults.language().to_owned()),
    ];
    for (name, value) in creative_defaults {
        if !values.contains_key(name) {
            values.insert(name.to_owned(), value);
            inherited.insert(name.to_owned());
        }
    }
    if title_card_literal
        && !values.contains_key("ratio")
        && let Some(aspect_ratio) = values.get("aspect-ratio").cloned()
    {
        values.insert("ratio".to_owned(), aspect_ratio);
        inherited.insert("ratio".to_owned());
    }
    let mode = values
        .get("mode")
        .and_then(|value| AudioMode::parse(value))
        .or(schema.mode());
    if kind == GenerationKind::Audio
        && let Some(schema_mode) = schema.mode()
        && mode != Some(schema_mode)
    {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("mode")
            .with_expected(schema_mode.as_str().to_owned()),
        );
    }
    if kind == GenerationKind::Audio
        && let Some(mode) = mode
    {
        values
            .entry("mode".to_owned())
            .or_insert_with(|| mode.as_str().to_owned());
    }
    if kind == GenerationKind::Audio && mode.is_none() {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("mode")
            .with_expected("tts, music or sfx"),
        );
    }
    for (name, rule) in schema.parameters() {
        if !rule.applies_to(mode) {
            continue;
        }
        if !values.contains_key(name)
            && let Some(default) = rule.default_value()
        {
            values.insert(name.clone(), default.to_owned());
            inherited.insert(name.clone());
        }
        let Some(value) = values.get(name) else {
            if rule.required() {
                diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::INVALID_PARAMETER,
                        Severity::Error,
                        definition.clone(),
                        revision.clone(),
                    )
                    .with_field(name.clone())
                    .with_expected("a value"),
                );
            }
            continue;
        };
        if let Err(expected) = rule.validate(value) {
            let code = if inherited.contains(name) {
                DiagnosticCode::INVALID_CREATIVE_DEFAULT
            } else {
                DiagnosticCode::INVALID_PARAMETER
            };
            diagnostics.push(
                Diagnostic::new(code, Severity::Error, definition.clone(), revision.clone())
                    .with_field(name.clone())
                    .with_expected(expected),
            );
        }
    }
    for name in source_params
        .map(|params| params.attributes().keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default()
    {
        if is_structural_key(&name) {
            let valid_here = match name.as_str() {
                "mode" => kind == GenerationKind::Audio,
                "vision" | "doc-glossary" => kind == GenerationKind::Text,
                "provider" | "model" => true,
                _ => true,
            };
            if !valid_here {
                diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::INVALID_PARAMETER,
                        Severity::Error,
                        definition.clone(),
                        revision.clone(),
                    )
                    .with_field(name)
                    .with_expected("a parameter declared by the model schema"),
                );
            }
            continue;
        }
        if is_creative_key(&name) {
            continue;
        }
        if schema.parameter(&name).is_none() {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_PARAMETER,
                    Severity::Error,
                    definition.clone(),
                    revision.clone(),
                )
                .with_field(name.clone())
                .with_expected("a parameter declared by the model schema"),
            );
        }
    }
    let policy = TextPromptPolicy::new()
        .with_vision(boolean_param(&values, "vision"))
        .with_doc_glossary(boolean_param(&values, "doc-glossary"));
    let consumer = match kind {
        GenerationKind::Text => Consumer::TextPrompt(policy),
        GenerationKind::Image => Consumer::ImagePrompt,
        GenerationKind::Video => Consumer::VideoPrompt,
        GenerationKind::Audio => Consumer::AudioPrompt(mode.unwrap_or(AudioMode::Tts)),
    };
    let raw_usages = snapshot.raw_usages.get(&path).cloned().unwrap_or_default();
    let prompt_text = prompt_override
        .map(str::to_owned)
        .or_else(|| row.details.prompt.clone())
        .unwrap_or_default();
    let mut title_card_prompt: Option<String> = None;
    let prompt_input = if title_card_literal {
        let (literal, reference_span) = match prompt_override {
            Some(prompt) => (
                prompt.to_owned(),
                syntax::scan_references(prompt, &[0..prompt.len()])
                    .next()
                    .map(|reference| reference.span()),
            ),
            None => {
                let raw_text = snapshot.text(&path).unwrap_or_default();
                let mut literal_fragments = Vec::new();
                let mut cursor = row
                    .details
                    .prompt_ranges
                    .first()
                    .map(|range| range.start)
                    .unwrap_or(0);
                if let Some(last) = row.details.prompt_ranges.last() {
                    push_literal_prompt_ranges(
                        raw_text,
                        &row.details.prompt_ranges,
                        &mut cursor,
                        last.end,
                        true,
                        &mut literal_fragments,
                    );
                }
                let mut literal = String::new();
                for fragment in literal_fragments {
                    if let CompiledFragment::Text(text) = fragment {
                        literal.push_str(&text);
                    }
                }
                (
                    literal,
                    syntax::scan_references(raw_text, &row.details.prompt_ranges)
                        .next()
                        .map(|reference| reference.span()),
                )
            }
        };
        if let Some(span) = reference_span {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_PARAMETER,
                    Severity::Error,
                    span,
                    revision.clone(),
                )
                .with_field("prompt")
                .with_expected(
                    "title card text cannot contain references; connect the image as first-frame",
                ),
            );
        }
        title_card_prompt = Some(literal);
        PromptInput {
            text: String::new(),
            literal_ranges: Vec::new(),
            usages: Vec::new(),
            decode_xml: false,
        }
    } else {
        match prompt_override {
            Some(prompt) => {
                let mut usages = Vec::new();
                let mut budget = MAX_REFERENCE_COUNT;
                collect_references(
                    prompt,
                    &[0..prompt.len()],
                    UsageOrigin::Prompt,
                    &revision,
                    &mut budget,
                    &mut usages,
                    &mut diagnostics,
                );
                PromptInput {
                    text: prompt.to_owned(),
                    literal_ranges: if prompt.is_empty() {
                        Vec::new()
                    } else {
                        vec![0..prompt.len()]
                    },
                    usages,
                    decode_xml: false,
                }
            }
            None => PromptInput {
                text: snapshot.text(&path).unwrap_or_default().to_owned(),
                literal_ranges: row.details.prompt_ranges.clone(),
                usages: raw_usages
                    .iter()
                    .filter(|usage| usage.origin == UsageOrigin::Prompt)
                    .cloned()
                    .collect(),
                decode_xml: true,
            },
        }
    };
    if prompt_text.chars().count() > MAX_PROMPT_CHARACTERS {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::LIMIT_EXCEEDED,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("prompt")
            .with_expected(format!("at most {MAX_PROMPT_CHARACTERS} characters")),
        );
    }
    let mut collector = SlotCollector::default();
    let mut fragments: Vec<CompiledFragment> = Vec::new();
    let mut requests: Vec<MediaFactRequest> = Vec::new();
    let mut glossary: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeMap<String, Option<u32>> = BTreeMap::new();
    let mut style_references: Vec<(usize, u32)> = Vec::new();
    let mut upstream_reported: BTreeSet<String> = BTreeSet::new();
    let mut parameters = Vec::new();
    let mut input_usages = raw_usages
        .iter()
        .filter(|usage| usage.origin == UsageOrigin::Input)
        .cloned()
        .collect::<Vec<_>>();
    input_usages.sort_by_key(|usage| usage.range.start);
    let mut explicit_visual_roots: BTreeSet<SymbolId> = BTreeSet::new();
    let mut explicit_visual_variants: BTreeSet<(SymbolId, SymbolId)> = BTreeSet::new();
    for (index, usage) in input_usages.iter().enumerate() {
        let Some(role) = usage.role.as_deref().and_then(InputRole::parse) else {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_PARAMETER,
                    Severity::Error,
                    usage.range.clone(),
                    revision.clone(),
                )
                .with_field("role")
                .with_expected("a structured input role"),
            );
            continue;
        };
        let resolved = match resolve_internal(snapshot, &usage.target) {
            Ok(resolved) => resolved,
            Err(failure) => {
                diagnostics.push(failure.diagnostic(&revision, &usage.segments));
                continue;
            }
        };
        if role == InputRole::Sequence {
            continue;
        }
        if role != InputRole::SystemContext {
            record_explicit_visual_media(
                snapshot,
                &resolved,
                &mut explicit_visual_roots,
                &mut explicit_visual_variants,
            );
        }
        if let Some(media) = resolved.media() {
            validate_frame_media(
                snapshot,
                facts,
                media,
                &mut requests,
                &mut diagnostics,
                usage
                    .segments
                    .selector
                    .clone()
                    .unwrap_or_else(|| usage.range.clone()),
                &revision,
            );
        }
        let effect = reference_effect_with_mode(
            &resolved,
            &usage.target,
            Consumer::Input(role),
            schema,
            compile_mode,
            false,
            &[],
        );
        for diagnostic in &effect.diagnostics {
            diagnostics.push(
                diagnostic
                    .clone()
                    .with_range(usage.range.clone())
                    .with_revision(revision.clone()),
            );
        }
        if matches!(role, InputRole::SystemContext | InputRole::ControlPose) {
            for fragment in expand_effect_fragments(snapshot, &effect, &mut glossary) {
                if let EffectFragment::Text(text) = fragment {
                    fragments.push(CompiledFragment::Text(text));
                }
            }
        }
        parameters.extend(effect.parameters.iter().cloned());
        collector.import(
            &effect,
            &[],
            u32::try_from(index).unwrap_or(u32::MAX),
            true,
            &mut fragments,
        );
    }
    if let Some(literal) = title_card_prompt
        && !literal.is_empty()
    {
        fragments.push(CompiledFragment::Text(literal));
    }
    let mut prompt_usages = prompt_input.usages.clone();
    prompt_usages.sort_by_key(|usage| usage.range.start);
    let prompt_resolved = prompt_usages
        .iter()
        .map(|usage| resolve_internal(snapshot, &usage.target))
        .collect::<Vec<_>>();
    for resolved in &prompt_resolved {
        if let Ok(resolved) = resolved {
            record_explicit_visual_media(
                snapshot,
                resolved,
                &mut explicit_visual_roots,
                &mut explicit_visual_variants,
            );
        }
    }
    let prompt_ranges = prompt_input.literal_ranges.clone();
    let literal_text = prompt_input.text.as_str();
    let decode_xml = prompt_input.decode_xml;
    let image_or_video = matches!(kind, GenerationKind::Image | GenerationKind::Video);
    let prompt_quoted = if image_or_video {
        quoted_prompt_ranges(literal_text, &prompt_ranges)
    } else {
        Vec::new()
    };
    let character_names = if image_or_video {
        character_names_in_scope(snapshot, row.scope())
    } else {
        Vec::new()
    };
    if image_or_video && !prompt_ranges.is_empty() {
        let mut blocked = prompt_quoted.clone();
        blocked.extend(prompt_usages.iter().map(|usage| usage.range.clone()));
        let blocked = merge_ranges(blocked);
        diagnostics.extend(plain_character_name_warnings(
            literal_text,
            &prompt_ranges,
            &blocked,
            &character_names,
            &revision,
        ));
    }
    let mut expanded_names_warned: BTreeSet<(String, String)> = BTreeSet::new();
    let mut long_styles_reported: BTreeSet<String> = BTreeSet::new();
    let mut literal_cursor = prompt_ranges.first().map(|range| range.start).unwrap_or(0);
    for (index, (usage, resolved)) in prompt_usages.iter().zip(prompt_resolved).enumerate() {
        if !prompt_ranges.is_empty() {
            push_literal_prompt_ranges(
                literal_text,
                &prompt_ranges,
                &mut literal_cursor,
                usage.range.start,
                decode_xml,
                &mut fragments,
            );
            literal_cursor = literal_cursor.max(usage.range.end);
        }
        let sequence = 1000u32.saturating_add(u32::try_from(index).unwrap_or(u32::MAX));
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(failure) => {
                diagnostics.push(failure.diagnostic(&revision, &usage.segments));
                continue;
            }
        };
        if let Some(source) = resolved.source_symbol() {
            let invalid = snapshot
                .row(source.as_str())
                .and_then(|row| snapshot.files.get(row.file()))
                .is_some_and(|file| !file.valid);
            if invalid && upstream_reported.insert(resolved.address().to_owned()) {
                diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::UPSTREAM_SOURCE_INVALID,
                        Severity::Error,
                        usage.range.clone(),
                        revision.clone(),
                    )
                    .with_field("upstream"),
                );
            }
        }
        let selector = usage.target.selector();
        let quoted = range_inside_quotes(&prompt_quoted, &usage.range);
        let selects_character_name = resolved.entity_kind() == Some(EntityKind::Character)
            && selector == Some(SelectorValue::Name);
        if image_or_video && selects_character_name && !quoted {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::PROMPT_CHARACTER_NAME,
                    Severity::Warning,
                    usage.range.clone(),
                    revision.clone(),
                )
                .with_value(resolved.display_name().to_owned()),
            );
        }
        let suppress_implicit_visual = selector.is_none()
            && match resolved.category() {
                SymbolCategory::Entity => resolved
                    .source_symbol()
                    .is_some_and(|root| explicit_visual_roots.contains(root)),
                SymbolCategory::Variant => resolved.source_symbol().is_some_and(|root| {
                    snapshot
                        .row(resolved.address())
                        .and_then(|row| row.members().first())
                        .is_some_and(|variant| {
                            explicit_visual_variants.contains(&(root.clone(), variant.clone()))
                        })
                }),
                SymbolCategory::Document
                | SymbolCategory::Section
                | SymbolCategory::Media
                | SymbolCategory::GenerationNode
                | SymbolCategory::TimeMarker
                | SymbolCategory::Project => false,
            };
        let dedupe_bare_text = selector.is_none()
            && matches!(
                resolved.category(),
                SymbolCategory::Entity
                    | SymbolCategory::Variant
                    | SymbolCategory::Document
                    | SymbolCategory::Section
            );
        let fragment_start = fragments.len();
        let repeated = if dedupe_bare_text {
            seen.get(resolved.address()).copied()
        } else {
            None
        };
        if let Some(first_group) = repeated {
            fragments.extend(repeated_reference_fragment(
                &resolved,
                &consumer,
                schema,
                first_group,
                &character_names,
            ));
        } else {
            if let Some(media) = resolved.media() {
                validate_frame_media(
                    snapshot,
                    facts,
                    media,
                    &mut requests,
                    &mut diagnostics,
                    usage
                        .segments
                        .selector
                        .clone()
                        .unwrap_or_else(|| usage.range.clone()),
                    &revision,
                );
            }
            let effect = reference_effect_with_mode(
                &resolved,
                &usage.target,
                consumer.clone(),
                schema,
                compile_mode,
                suppress_implicit_visual,
                &character_names,
            );
            for diagnostic in &effect.diagnostics {
                if diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME
                    && (quoted
                        || !expanded_names_warned.insert((
                            resolved.address().to_owned(),
                            diagnostic.value().unwrap_or_default().to_owned(),
                        )))
                {
                    continue;
                }
                if diagnostic.code() == DiagnosticCode::STYLE_DEFAULT_LONG
                    && !long_styles_reported.insert(resolved.address().to_owned())
                {
                    continue;
                }
                diagnostics.push(
                    diagnostic
                        .clone()
                        .with_range(usage.range.clone())
                        .with_revision(revision.clone()),
                );
            }
            parameters.extend(effect.parameters.iter().cloned());
            let effect_fragments = expand_effect_fragments(snapshot, &effect, &mut glossary);
            collector.import(&effect, &effect_fragments, sequence, false, &mut fragments);
            if dedupe_bare_text {
                let group = first_slot_group(fragments.get(fragment_start..).unwrap_or_default());
                seen.insert(resolved.address().to_owned(), group);
                if let Some(group) = group
                    && consumer == Consumer::ImagePrompt
                    && resolved.entity_kind() == Some(EntityKind::Style)
                {
                    style_references.push((fragment_start, group));
                }
            }
        }
        if image_or_video && !quoted && !selects_character_name {
            let mut names = expanded_character_names(
                fragments.get(fragment_start..).unwrap_or_default(),
                &character_names,
            );
            if dedupe_bare_text
                && resolved.entity_kind() == Some(EntityKind::Prop)
                && preferred_english_anchor(&resolved, &consumer, schema).is_none()
            {
                names.extend(character_names_in_display_name(&resolved, &character_names));
            }
            for name in names {
                if expanded_names_warned.insert((resolved.address().to_owned(), name.clone())) {
                    diagnostics.push(expanded_character_name_warning(
                        &resolved,
                        &name,
                        usage.range.clone(),
                        &revision,
                    ));
                }
            }
        }
    }
    if let Some(last_end) = prompt_ranges.last().map(|range| range.end) {
        push_literal_prompt_ranges(
            literal_text,
            &prompt_ranges,
            &mut literal_cursor,
            last_end,
            decode_xml,
            &mut fragments,
        );
    }
    for effect in parameters {
        if source_params.is_some_and(|params| params.get(&effect.name).is_some()) {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_PARAMETER,
                    Severity::Warning,
                    definition.clone(),
                    revision.clone(),
                )
                .with_field(effect.name.clone())
                .with_expected("the explicit parameter value"),
            );
        } else {
            if let Some(rule) = schema.parameter(&effect.name)
                && let Err(expected) = rule.validate(&effect.value)
            {
                diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::INVALID_PARAMETER,
                        Severity::Error,
                        definition.clone(),
                        revision.clone(),
                    )
                    .with_field(effect.name.clone())
                    .with_expected(expected),
                );
            }
            values.insert(effect.name.clone(), effect.value.clone());
        }
    }
    if consumer_is_doc_glossary(&consumer) && !glossary.is_empty() {
        let glossary_text = glossary
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        fragments.push(CompiledFragment::Text(glossary_text));
    }
    let language_name = schema.language_parameter().unwrap_or("language");
    if kind == GenerationKind::Text
        && schema.parameter(language_name).is_none()
        && let Some(language) = values.get("language").cloned()
    {
        fragments.push(CompiledFragment::Language(language));
    }
    let (mut slots, group_indexes) = assign_slots(
        &collector,
        schema,
        &mut diagnostics,
        &path,
        &revision,
        definition.clone(),
    );
    append_style_image_anchors(&mut fragments, &style_references, &slots, &group_indexes);
    for slot in &mut slots {
        if let Some(path) = slot_media_path(snapshot, &slot.source) {
            slot.digest = facts
                .get(&path)
                .or_else(|| snapshot.facts.get(&path))
                .and_then(|entry| entry.source_digest())
                .map(str::to_owned);
        }
    }
    if slots.len() > MAX_SLOT_COUNT {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::LIMIT_EXCEEDED,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("slots")
            .with_expected(format!("at most {MAX_SLOT_COUNT} slots")),
        );
    }
    let parts = prompt_parts(&fragments, &group_indexes);
    let compiled_characters = parts
        .iter()
        .map(|part| match part {
            PromptPart::Text(text) => text.chars().count(),
            PromptPart::Language(language) => language.chars().count(),
            PromptPart::Slot(_) => 0,
        })
        .sum::<usize>();
    if compiled_characters > MAX_PROMPT_CHARACTERS {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::LIMIT_EXCEEDED,
                Severity::Error,
                definition.clone(),
                revision.clone(),
            )
            .with_field("prompt")
            .with_expected(format!("at most {MAX_PROMPT_CHARACTERS} characters")),
        );
    }
    if diagnostics.iter().any(Diagnostic::has_error) {
        return CompileResult::Invalid(diagnostics);
    }
    if !requests.is_empty() {
        return CompileResult::Pending(requests);
    }
    let params = TypedParams { values };
    let content_bound = slots.iter().all(|slot| match &slot.source {
        SlotSource::Media { .. } | SlotSource::Marker { .. } => slot.digest.is_some(),
        SlotSource::TextOutput { node } => snapshot
            .text_outputs
            .contains_key(&NodeKey::global(node.clone())),
        SlotSource::PendingUpstream { .. } => false,
    });
    let (fingerprint, legacy_fingerprint) =
        compile_fingerprints(snapshot, node, schema, mode, &params, &parts, &slots);
    CompileResult::Ready(CompilePlan {
        node: node.clone(),
        fingerprint,
        legacy_fingerprint,
        content_bound,
        prompt: parts,
        rendered_prompt: None,
        slots,
        params,
        diagnostics,
    })
}

fn consumer_is_doc_glossary(consumer: &Consumer) -> bool {
    match consumer {
        Consumer::TextPrompt(policy) => policy.doc_glossary(),
        Consumer::ImagePrompt
        | Consumer::VideoPrompt
        | Consumer::AudioPrompt(_)
        | Consumer::Input(_)
        | Consumer::ExpandedDocument
        | Consumer::EntityDescription
        | Consumer::Chat
        | Consumer::Display => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompileResult, InputRole, ModelSchema, ParameterRule, ParameterValueType, PromptPart,
        compile, parse_source, parse_source_in_scope, resolve, update_snapshot,
    };
    use crate::contracts::{
        CreativeDefaults, DiagnosticCode, FileDelta, MarkdownAnchor, MarkdownField,
        MarkdownFrontMatter, MarkdownHeading, MarkdownSourceView, MediaType, NodeKey,
        SemanticUpdate, SourceFile, SymbolId, SymbolScope, Target,
    };
    use crate::{MediaFactEntry, MediaFactResult, MediaFacts};
    use std::sync::Arc;

    #[test]
    fn source_documents_compile_and_resolve_anchored_sections() {
        let parse = |document_kind: &str| {
            let text = format!(
                "---\nid: novel-ch001\nkind: {document_kind}\nname: Chapter 1\n---\n\n### Paragraph 1 {{#p01}}\n\nRain.\n\n### Paragraph 2 {{#p02}}\n\nSee @{{novel-ch001/p01}}.\n"
            );
            let range = |value: &str| {
                let start = text.find(value).expect("fixture value");
                start..start + value.len()
            };
            let headings = ["p01", "p02"].map(|anchor| {
                let anchor_range = range(&format!("{{#{anchor}}}"));
                let start = anchor_range.start - "### Paragraph 1 ".len();
                MarkdownHeading::new(
                    3,
                    start..anchor_range.end,
                    start + "### ".len()..anchor_range.start - 1,
                    start..text.len(),
                    Some(MarkdownAnchor::new(
                        anchor,
                        anchor_range.clone(),
                        anchor_range.start + 2..anchor_range.end - 1,
                    )),
                )
            });
            let front_matter = MarkdownFrontMatter::new()
                .with_id(MarkdownField::new("novel-ch001", range("novel-ch001")))
                .with_kind(MarkdownField::new(document_kind, range(document_kind)))
                .with_name(MarkdownField::new("Chapter 1", range("Chapter 1")));
            let view = MarkdownSourceView::new("r1")
                .with_front_matter(front_matter)
                .with_headings(headings.to_vec())
                .with_scannable_ranges(vec![range("See @{novel-ch001/p01}.")]);
            parse_source(
                SourceFile::new(
                    "docs/source/novel-ch001.md".to_owned(),
                    "r1".to_owned(),
                    Arc::from(text.as_bytes()),
                ),
                Some(view),
            )
        };

        let delta = parse("source");
        assert!(delta.is_valid());
        assert!(delta.diagnostics().is_empty(), "{:?}", delta.diagnostics());
        let snapshot = update_snapshot(None, SemanticUpdate::new().with_file(delta));
        let diagnostics = snapshot.diagnostics("docs/source/novel-ch001.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let target = Target::parse("@{novel-ch001/p01}").expect("section target");
        assert!(resolve(&snapshot, &target).is_ok());
        assert_eq!(snapshot.references(&target).len(), 1);

        let unknown = parse("novel");
        assert_eq!(unknown.diagnostics().len(), 1);
        assert_eq!(
            unknown.diagnostics()[0].code(),
            DiagnosticCode::INVALID_MARKDOWN
        );
    }

    #[test]
    fn title_card_prompt_stays_literal_and_rejects_references() {
        let literal = "<video-gen id=\"card\" name=\"Card\"><params provider=\"openflow-local\" model=\"title-card\" /><prompt>二十年前 &amp; 之后</prompt></video-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new().with_file(parse_source_in_scope(
                SourceFile::new(
                    "canvases/main/nodes/card.xml".to_owned(),
                    "r1".to_owned(),
                    Arc::from(literal.as_bytes()),
                ),
                None,
                SymbolScope::Global,
            )),
        );
        let node = SymbolId::parse("card").expect("node id");
        let schema = ModelSchema::new("openflow-local", "title-card");
        let plan = match compile(&snapshot, &node, &schema, &MediaFacts::new()) {
            CompileResult::Ready(plan) => plan,
            other => panic!("expected ready plan: {other:?}"),
        };
        assert_eq!(plan.prompt().len(), 1);
        let text = plan
            .prompt()
            .iter()
            .filter_map(|part| match part {
                PromptPart::Text(text) => Some(text.as_str()),
                PromptPart::Language(_) | PromptPart::Slot(_) => None,
            })
            .collect::<String>();
        assert_eq!(text, "二十年前 & 之后");

        let referenced = "<video-gen id=\"card\" name=\"Card\"><params provider=\"openflow-local\" model=\"title-card\" /><prompt>@{hero}</prompt></video-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "entities/hero.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(
                            "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Daily\"><desc /></variant></entity>\n"
                                .as_bytes(),
                        ),
                    ),
                    None,
                    SymbolScope::Global,
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/main/nodes/card.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(referenced.as_bytes()),
                    ),
                    None,
                    SymbolScope::Global,
                )),
        );
        let diagnostics = match compile(&snapshot, &node, &schema, &MediaFacts::new()) {
            CompileResult::Invalid(diagnostics) => diagnostics,
            other => panic!("expected invalid plan: {other:?}"),
        };
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.code() == DiagnosticCode::INVALID_PARAMETER
                && diagnostic.field() == Some("prompt")
                && diagnostic.expected()
                    == Some("title card text cannot contain references; connect the image as first-frame")
        }), "{diagnostics:?}");
    }

    fn title_card_compile_schema() -> ModelSchema {
        ModelSchema::new("openflow-local", "title-card")
            .with_role(InputRole::FirstFrame)
            .with_capacity(1, 0, 0)
            .with_parameter(
                "ratio",
                ParameterRule::new(ParameterValueType::Enum)
                    .with_allowed_values(["16:9", "9:16", "1:1", "4:3", "21:9"])
                    .with_default("16:9"),
            )
    }

    fn title_card_snapshot(node: &str, defaults: CreativeDefaults) -> crate::SemanticSnapshot {
        update_snapshot(
            None,
            SemanticUpdate::new()
                .with_defaults(defaults)
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/main/nodes/card.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(node.as_bytes()),
                    ),
                    None,
                    SymbolScope::Global,
                )),
        )
    }

    #[test]
    fn title_card_ratio_follows_creative_default_when_unset() {
        let node = "<video-gen id=\"card\" name=\"Card\"><params provider=\"openflow-local\" model=\"title-card\" /><prompt /></video-gen>\n";
        let schema = title_card_compile_schema();
        let node_key = SymbolId::parse("card").expect("node id");
        let defaults = CreativeDefaults::new("9:16", "1080p", 24, "en").expect("defaults");
        let snapshot = title_card_snapshot(node, defaults);
        let plan = match compile(&snapshot, &node_key, &schema, &MediaFacts::new()) {
            CompileResult::Ready(plan) => plan,
            other => panic!("expected ready plan: {other:?}"),
        };
        assert_eq!(plan.params().get("ratio"), Some("9:16"));

        let explicit = "<video-gen id=\"card\" name=\"Card\"><params provider=\"openflow-local\" model=\"title-card\" ratio=\"1:1\" /><prompt /></video-gen>\n";
        let defaults = CreativeDefaults::new("9:16", "1080p", 24, "en").expect("defaults");
        let snapshot = title_card_snapshot(explicit, defaults);
        let plan = match compile(&snapshot, &node_key, &schema, &MediaFacts::new()) {
            CompileResult::Ready(plan) => plan,
            other => panic!("expected ready plan: {other:?}"),
        };
        assert_eq!(plan.params().get("ratio"), Some("1:1"));

        let defaults = CreativeDefaults::new("3:2", "1080p", 24, "en").expect("defaults");
        let snapshot = title_card_snapshot(node, defaults);
        let diagnostics = match compile(&snapshot, &node_key, &schema, &MediaFacts::new()) {
            CompileResult::Invalid(diagnostics) => diagnostics,
            other => panic!("expected invalid plan: {other:?}"),
        };
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.code() == DiagnosticCode::INVALID_CREATIVE_DEFAULT
                && diagnostic.field() == Some("ratio")
        }));
    }

    #[test]
    fn title_card_first_frame_input_binds_media_without_changing_literal_prompt() {
        let entity = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>Base</desc><media id=\"portrait\" src=\"media/imports/hero.png\" name=\"Portrait\" /></variant></entity>\n";
        let node = "<video-gen id=\"card\" name=\"Card\"><params provider=\"openflow-local\" model=\"title-card\" /><inputs><ref role=\"first-frame\" target=\"hero/default\" /></inputs><prompt>二十年前</prompt></video-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(parse_source(
                    SourceFile::new(
                        "entities/hero.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(entity.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/main/nodes/card.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(node.as_bytes()),
                    ),
                    None,
                    SymbolScope::Global,
                ))
                .with_media_facts(MediaFactResult::new(
                    "media/imports/hero.png",
                    "r1",
                    MediaFactEntry::new().with_media_type(MediaType::Image),
                )),
        );
        let schema = title_card_compile_schema();
        let node_key = SymbolId::parse("card").expect("node id");
        let plan = match compile(&snapshot, &node_key, &schema, &MediaFacts::new()) {
            CompileResult::Ready(plan) => plan,
            other => panic!("expected ready plan: {other:?}"),
        };
        assert_eq!(plan.slots().len(), 1);
        assert_eq!(plan.slots()[0].role(), InputRole::FirstFrame);
        let text = plan
            .prompt()
            .iter()
            .filter_map(|part| match part {
                PromptPart::Text(text) => Some(text.as_str()),
                PromptPart::Language(_) | PromptPart::Slot(_) => None,
            })
            .collect::<String>();
        assert_eq!(text, "二十年前");
    }

    #[test]
    fn bom_entity_duplicate_id_preserves_single_same_file_related_location() -> Result<(), String> {
        let source = "\u{feff}<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Young\">\n    <desc>A</desc>\n  </variant>\n  <variant id=\"elder\" name=\"Elder\">\n    <desc>B</desc>\n  </variant>\n  <variant id=\"elder\" name=\"Older\">\n    <desc>C</desc>\n  </variant>\n</entity>\n";
        let delta = parse_source(
            SourceFile::new(
                "entities/linxiao.xml".to_owned(),
                "r1".to_owned(),
                Arc::from(source.as_bytes()),
            ),
            None,
        );
        let diagnostic = delta
            .diagnostics()
            .iter()
            .find(|item| item.code() == DiagnosticCode::DUPLICATE_ID)
            .ok_or_else(|| "missing duplicate id diagnostic".to_owned())?;
        assert_eq!(source.get(diagnostic.range().clone()), Some("elder"));
        assert_eq!(diagnostic.related().len(), 1);
        let related = diagnostic
            .related()
            .first()
            .ok_or_else(|| "missing related location".to_owned())?;
        assert_eq!(related.path(), None);
        assert_eq!(source.get(related.range().clone()), Some("elder"));
        assert!(related.range().start < diagnostic.range().start);
        Ok(())
    }

    #[test]
    fn bom_xml_unescaped_entity_shifts_quick_fix_range() -> Result<(), String> {
        let entity_source = "\u{feff}<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Young\">\n    <desc>A & B</desc>\n  </variant>\n</entity>\n";
        let entity_delta = parse_source(
            SourceFile::new(
                "entities/linxiao.xml".to_owned(),
                "r1".to_owned(),
                Arc::from(entity_source.as_bytes()),
            ),
            None,
        );
        let entity_diagnostic = entity_delta
            .diagnostics()
            .iter()
            .find(|item| item.code() == DiagnosticCode::INVALID_XML)
            .ok_or_else(|| "missing entity invalid xml diagnostic".to_owned())?;
        let entity_fix = entity_diagnostic
            .fix()
            .ok_or_else(|| "missing entity quick fix".to_owned())?;
        assert_eq!(entity_source.get(entity_fix.range().clone()), Some("&"));
        assert_eq!(entity_fix.replacement(), "&amp;");

        let node_source = "\u{feff}<image-gen id=\"poster\" name=\"Poster\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>a < b</prompt>\n</image-gen>\n";
        let node_delta = parse_source_in_scope(
            SourceFile::new(
                "canvases/main/nodes/poster.xml".to_owned(),
                "r1".to_owned(),
                Arc::from(node_source.as_bytes()),
            ),
            None,
            crate::contracts::SymbolScope::Global,
        );
        let node_diagnostic = node_delta
            .diagnostics()
            .iter()
            .find(|item| item.code() == DiagnosticCode::INVALID_XML)
            .ok_or_else(|| "missing node invalid xml diagnostic".to_owned())?;
        let node_fix = node_diagnostic
            .fix()
            .ok_or_else(|| "missing node quick fix".to_owned())?;
        assert_eq!(node_source.get(node_fix.range().clone()), Some("<"));
        assert_eq!(node_fix.replacement(), "&lt;");
        Ok(())
    }

    #[test]
    fn mixed_media_and_text_outputs_do_not_emit_spurious_src_conflict() {
        let media_json = r#"{"version":2,"node":"shot02","src":"media/outputs/shot02.png"}"#;
        let media_delta = parse_source_in_scope(
            SourceFile::new(
                "canvases/main/results/shot02.json".to_owned(),
                "r1".to_owned(),
                Arc::from(media_json.as_bytes()),
            ),
            None,
            crate::contracts::SymbolScope::Global,
        );
        let text_delta = parse_source_in_scope(
            SourceFile::new(
                "canvases/main/results/shot02.md".to_owned(),
                "r1".to_owned(),
                Arc::from("generated text\n".as_bytes()),
            ),
            None,
            crate::contracts::SymbolScope::Global,
        );
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(media_delta)
                .with_file(text_delta),
        );
        let text_diagnostics = snapshot.diagnostics("canvases/main/results/shot02.md");
        assert_eq!(text_diagnostics.len(), 1);
        assert_eq!(
            text_diagnostics[0].code(),
            DiagnosticCode::OUTPUT_OWNER_CONFLICT
        );
        assert_eq!(text_diagnostics[0].field(), Some("node"));

        let media_diagnostics = snapshot.diagnostics("canvases/main/results/shot02.json");
        assert_eq!(media_diagnostics.len(), 1);
        assert_eq!(
            media_diagnostics[0].code(),
            DiagnosticCode::OUTPUT_OWNER_CONFLICT
        );
        assert_eq!(media_diagnostics[0].field(), Some("node"));

        let shared_first = parse_source_in_scope(
            SourceFile::new(
                "canvases/main/results/shot03.json".to_owned(),
                "r1".to_owned(),
                Arc::from(
                    r#"{"version":2,"node":"shot03","src":"media/outputs/shared.png"}"#.as_bytes(),
                ),
            ),
            None,
            crate::contracts::SymbolScope::Global,
        );
        let shared_second = parse_source_in_scope(
            SourceFile::new(
                "canvases/main/results/shot04.json".to_owned(),
                "r1".to_owned(),
                Arc::from(
                    r#"{"version":2,"node":"shot04","src":"media/outputs/shared.png"}"#.as_bytes(),
                ),
            ),
            None,
            crate::contracts::SymbolScope::Global,
        );
        let shared_snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(shared_first)
                .with_file(shared_second),
        );
        let shared_diagnostics = shared_snapshot.diagnostics("canvases/main/results/shot04.json");
        assert_eq!(shared_diagnostics.len(), 1);
        assert_eq!(
            shared_diagnostics[0].code(),
            DiagnosticCode::OUTPUT_OWNER_CONFLICT
        );
        assert_eq!(shared_diagnostics[0].field(), Some("src"));
    }

    #[test]
    fn number_parameter_rule_rejects_non_finite_floats() {
        let unbounded = ParameterRule::new(ParameterValueType::Number);
        assert_eq!(unbounded.validate("1.5"), Ok(()));
        assert_eq!(unbounded.validate("-0.25"), Ok(()));
        assert_eq!(unbounded.validate("0"), Ok(()));
        for non_finite in ["NaN", "nan", "inf", "-inf", "infinity", "-infinity", "INF"] {
            assert_eq!(
                unbounded.validate(non_finite),
                Err("a number".to_owned()),
                "expected {non_finite} to be rejected"
            );
        }

        let ranged = ParameterRule::new(ParameterValueType::Number).with_numeric_range(0, 10);
        assert_eq!(ranged.validate("5.5"), Ok(()));
        assert_eq!(ranged.validate("NaN"), Err("a number".to_owned()));
        assert_eq!(ranged.validate("inf"), Err("a number".to_owned()));
    }

    #[test]
    fn removing_duplicate_entity_file_preserves_surviving_child_index() {
        let entity = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>Base</desc></variant></entity>\n";
        let first = parse_source(
            SourceFile::new(
                "entities/hero-a.xml".to_owned(),
                "r1".to_owned(),
                Arc::from(entity.as_bytes()),
            ),
            None,
        );
        let second = parse_source(
            SourceFile::new(
                "entities/hero-b.xml".to_owned(),
                "r1".to_owned(),
                Arc::from(entity.as_bytes()),
            ),
            None,
        );
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new().with_file(first).with_file(second),
        );
        assert_eq!(
            snapshot.children_of("hero"),
            Some(&["hero/default".to_owned()][..])
        );

        let after_first_removal = update_snapshot(
            Some(&snapshot),
            SemanticUpdate::new().with_file(FileDelta::remove("entities/hero-a.xml")),
        );
        assert_eq!(
            after_first_removal.children_of("hero"),
            Some(&["hero/default".to_owned()][..])
        );

        let after_second_removal = update_snapshot(
            Some(&after_first_removal),
            SemanticUpdate::new().with_file(FileDelta::remove("entities/hero-b.xml")),
        );
        assert_eq!(after_second_removal.children_of("hero"), None);
    }

    #[test]
    fn removing_conflicting_output_file_restores_surviving_media_and_text_outputs()
    -> Result<(), String> {
        let canvas = SymbolId::parse("main").map_err(|error| format!("{error:?}"))?;
        let scope = SymbolScope::Canvas(canvas);
        let media_a = parse_source_in_scope(
            SourceFile::new(
                "canvases/a/results/shot02.json".to_owned(),
                "r1".to_owned(),
                Arc::from(
                    r#"{"version":2,"node":"shot02","src":"media/outputs/shot02-a.png"}"#
                        .as_bytes(),
                ),
            ),
            None,
            scope.clone(),
        );
        let media_b = parse_source_in_scope(
            SourceFile::new(
                "canvases/b/results/shot02.json".to_owned(),
                "r1".to_owned(),
                Arc::from(
                    r#"{"version":2,"node":"shot02","src":"media/outputs/shot02-b.png"}"#
                        .as_bytes(),
                ),
            ),
            None,
            scope.clone(),
        );
        let text_a = parse_source_in_scope(
            SourceFile::new(
                "canvases/a/results/shot03.md".to_owned(),
                "r1".to_owned(),
                Arc::from("alpha text\n".as_bytes()),
            ),
            None,
            scope.clone(),
        );
        let text_b = parse_source_in_scope(
            SourceFile::new(
                "canvases/b/results/shot03.md".to_owned(),
                "r1".to_owned(),
                Arc::from("beta text\n".as_bytes()),
            ),
            None,
            scope.clone(),
        );
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(media_a)
                .with_file(media_b)
                .with_file(text_a)
                .with_file(text_b),
        );
        let media_node = SymbolId::parse("shot02").map_err(|error| format!("{error:?}"))?;
        let text_node = SymbolId::parse("shot03").map_err(|error| format!("{error:?}"))?;
        let media_key = NodeKey::new(scope.clone(), media_node);
        let text_key = NodeKey::new(scope, text_node);

        let after_removing_b = update_snapshot(
            Some(&snapshot),
            SemanticUpdate::new()
                .with_file(FileDelta::remove("canvases/b/results/shot02.json"))
                .with_file(FileDelta::remove("canvases/b/results/shot03.md")),
        );
        assert_eq!(
            after_removing_b.output_media_in(&media_key),
            Some(("media/outputs/shot02-a.png", MediaType::Image))
        );
        assert_eq!(
            after_removing_b
                .text_outputs
                .get(&text_key)
                .map(|output| output.body()),
            Some("alpha text\n")
        );

        let after_removing_all = update_snapshot(
            Some(&after_removing_b),
            SemanticUpdate::new()
                .with_file(FileDelta::remove("canvases/a/results/shot02.json"))
                .with_file(FileDelta::remove("canvases/a/results/shot03.md")),
        );
        assert_eq!(after_removing_all.output_media_in(&media_key), None);
        assert!(after_removing_all.text_outputs.get(&text_key).is_none());
        Ok(())
    }

    #[test]
    fn media_output_src_conflict_uses_per_file_source() -> Result<(), String> {
        let scope =
            SymbolScope::canvas(SymbolId::parse("main").map_err(|error| format!("{error:?}"))?);
        let out_a = parse_source_in_scope(
            SourceFile::new(
                "canvases/a/results/shota.json".to_owned(),
                "r1".to_owned(),
                Arc::from(r#"{"version":2,"node":"shota","src":"media/outputs/a.png"}"#.as_bytes()),
            ),
            None,
            scope.clone(),
        );
        let out_b = parse_source_in_scope(
            SourceFile::new(
                "canvases/b/results/shota.json".to_owned(),
                "r1".to_owned(),
                Arc::from(r#"{"version":2,"node":"shota","src":"media/outputs/b.png"}"#.as_bytes()),
            ),
            None,
            scope.clone(),
        );
        let out_c = parse_source_in_scope(
            SourceFile::new(
                "canvases/a/results/shotb.json".to_owned(),
                "r1".to_owned(),
                Arc::from(r#"{"version":2,"node":"shotb","src":"media/outputs/a.png"}"#.as_bytes()),
            ),
            None,
            scope,
        );
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(out_a)
                .with_file(out_b)
                .with_file(out_c),
        );
        assert!(
            !snapshot
                .diagnostics("canvases/a/results/shota.json")
                .iter()
                .any(|diagnostic| {
                    diagnostic.code() == DiagnosticCode::OUTPUT_OWNER_CONFLICT
                        && diagnostic.field() == Some("src")
                })
        );
        assert!(
            !snapshot
                .diagnostics("canvases/b/results/shota.json")
                .iter()
                .any(|diagnostic| {
                    diagnostic.code() == DiagnosticCode::OUTPUT_OWNER_CONFLICT
                        && diagnostic.field() == Some("src")
                })
        );
        let c_src_conflict = snapshot
            .diagnostics("canvases/a/results/shotb.json")
            .iter()
            .find(|diagnostic| {
                diagnostic.code() == DiagnosticCode::OUTPUT_OWNER_CONFLICT
                    && diagnostic.field() == Some("src")
            })
            .ok_or_else(|| {
                "expected OUTPUT_OWNER_CONFLICT with field src on shotb.json".to_owned()
            })?;
        assert!(
            c_src_conflict
                .related()
                .iter()
                .any(|related| related.path() == Some("canvases/a/results/shota.json"))
        );
        Ok(())
    }

    #[test]
    fn update_snapshot_refreshes_symbol_reference_diagnostics_on_media_fact_change() {
        let entity = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>Base</desc><media id=\"portrait\" src=\"media/imports/hero.png\" name=\"Portrait\" /></variant></entity>\n";
        let node = "<image-gen id=\"shot01\" name=\"Shot 01\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{hero#image}</prompt></image-gen>\n";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(parse_source(
                    SourceFile::new(
                        "entities/hero.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(entity.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/main/nodes/shot01.xml".to_owned(),
                        "r1".to_owned(),
                        Arc::from(node.as_bytes()),
                    ),
                    None,
                )),
        );
        assert!(
            snapshot
                .reference_diagnostics
                .get("canvases/main/nodes/shot01.xml")
                .is_none_or(Vec::is_empty)
        );
        let after_audio = update_snapshot(
            Some(&snapshot),
            SemanticUpdate::new().with_media_facts(MediaFactResult::new(
                "media/imports/hero.png",
                "r1",
                MediaFactEntry::new().with_media_type(MediaType::Audio),
            )),
        );
        assert!(
            after_audio
                .reference_diagnostics
                .get("canvases/main/nodes/shot01.xml")
                .is_some_and(|diagnostics| {
                    diagnostics.iter().any(|diagnostic| {
                        diagnostic.code() == DiagnosticCode::new("project_model.ref.media_missing")
                    })
                })
        );
        let after_image = update_snapshot(
            Some(&after_audio),
            SemanticUpdate::new().with_media_facts(MediaFactResult::new(
                "media/imports/hero.png",
                "r2",
                MediaFactEntry::new().with_media_type(MediaType::Image),
            )),
        );
        assert!(
            after_image
                .reference_diagnostics
                .get("canvases/main/nodes/shot01.xml")
                .is_none_or(Vec::is_empty)
        );
    }
}
