use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::contracts::{
    Diagnostic, DiagnosticCode, NodeKey, RelatedLocation, SemanticSnapshot, Severity,
    SymbolCategory, SymbolId, SymbolRow, SymbolScope, TextEdit, UsageOrigin,
};
use crate::language::FileTextEdits;
use crate::schema::{
    GenerationKind, escape_xml_attribute, escape_xml_text, is_generation_parameter_name,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum RecipeParamKind {
    Text,
    Number,
    Choice,
    EntityRef,
    MediaRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeParamSpec {
    pub key: String,
    pub label: String,
    pub kind: RecipeParamKind,
    pub required: bool,
    pub default_value: Option<String>,
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeNodeTemplate {
    pub slot_id: String,
    pub display_name: String,
    pub kind: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub prompt_template: String,
    pub params: BTreeMap<String, String>,
    pub offset_x: f32,
    pub offset_y: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeEdgeTemplate {
    pub from_slot: String,
    pub from_selector: Option<String>,
    pub to_slot: String,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubgraphRecipe {
    pub id: String,
    pub name: String,
    pub description: String,
    pub params: Vec<RecipeParamSpec>,
    pub nodes: Vec<RecipeNodeTemplate>,
    pub edges: Vec<RecipeEdgeTemplate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstantiatedNodeDraft {
    pub node_id: String,
    pub relative_path: String,
    pub xml_content: String,
    pub canvas_x: f32,
    pub canvas_y: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstantiatedSubgraph {
    pub recipe_id: String,
    pub nodes: Vec<InstantiatedNodeDraft>,
    pub slot_to_node_id: BTreeMap<String, String>,
}

impl SubgraphRecipe {
    pub fn validate(&self) -> Result<(), Vec<Diagnostic>> {
        let mut errors = Vec::new();
        if SymbolId::parse(&self.id).is_err() {
            errors.push(recipe_error(
                "project_model.recipe.invalid_id",
                "id",
                "a valid symbol id",
            ));
        }
        if self.nodes.is_empty() {
            errors.push(recipe_error(
                "project_model.recipe.empty_nodes",
                "nodes",
                "at least one node template",
            ));
        }

        let mut slots = BTreeSet::new();
        let mut parameter_keys = BTreeSet::new();
        for spec in &self.params {
            if spec.key.trim().is_empty() {
                errors.push(recipe_error(
                    "project_model.recipe.invalid_param_key",
                    "params",
                    "a non-empty parameter key",
                ));
            } else if !parameter_keys.insert(spec.key.clone()) {
                errors.push(recipe_error(
                    "project_model.recipe.duplicate_param",
                    &spec.key,
                    "unique parameter keys within recipe",
                ));
            }
        }
        for node in &self.nodes {
            if SymbolId::parse(&node.slot_id).is_err() {
                errors.push(recipe_error(
                    "project_model.recipe.invalid_slot_id",
                    &node.slot_id,
                    "a valid ASCII slot id",
                ));
            }
            if !slots.insert(node.slot_id.clone()) {
                errors.push(recipe_error(
                    "project_model.recipe.duplicate_slot",
                    &node.slot_id,
                    "unique slot_id within recipe",
                ));
            }
            if GenerationKind::parse(&node.kind).is_none() {
                errors.push(recipe_error(
                    "project_model.recipe.invalid_kind",
                    &node.kind,
                    "text-gen, image-gen, video-gen, or audio-gen",
                ));
            }
            for key in node.params.keys() {
                if !is_generation_parameter_name(key) {
                    errors.push(recipe_error(
                        "project_model.recipe.invalid_param_name",
                        key,
                        "ascii-parameter-name",
                    ));
                }
            }
        }

        for edge in &self.edges {
            if !slots.contains(&edge.from_slot) || !slots.contains(&edge.to_slot) {
                errors.push(recipe_error(
                    "project_model.recipe.dangling_edge",
                    &edge.to_slot,
                    "edges referencing existing slot_ids",
                ));
            }
            if edge.from_slot == edge.to_slot {
                errors.push(recipe_error(
                    "project_model.recipe.self_edge",
                    &edge.to_slot,
                    "acyclic edge between distinct slots",
                ));
            }
        }

        if has_cycle(&self.nodes, &self.edges) {
            errors.push(recipe_error(
                "project_model.recipe.cycle",
                "edges",
                "an acyclic slot graph",
            ));
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    pub fn instantiate(
        &self,
        instance_prefix: &str,
        provided_params: &BTreeMap<String, String>,
        origin_x: f32,
        origin_y: f32,
    ) -> Result<InstantiatedSubgraph, Vec<Diagnostic>> {
        self.validate()?;
        if SymbolId::parse(instance_prefix).is_err() {
            return Err(vec![recipe_error(
                "project_model.recipe.invalid_prefix",
                "instance_prefix",
                "a valid ASCII symbol id prefix",
            )]);
        }

        let mut resolved_params = BTreeMap::new();
        let mut missing = Vec::new();
        for spec in &self.params {
            let value = provided_params
                .get(&spec.key)
                .cloned()
                .or_else(|| spec.default_value.clone());
            match value {
                Some(v) => {
                    if spec.kind == RecipeParamKind::Choice
                        && !spec.choices.is_empty()
                        && !spec.choices.contains(&v)
                    {
                        missing.push(recipe_error(
                            "project_model.recipe.invalid_choice",
                            &spec.key,
                            "one of the declared choices",
                        ));
                    } else {
                        resolved_params.insert(spec.key.clone(), v);
                    }
                }
                None if spec.required => {
                    missing.push(recipe_error(
                        "project_model.recipe.missing_param",
                        &spec.key,
                        "a required recipe parameter value",
                    ));
                }
                None => {}
            }
        }
        if !missing.is_empty() {
            return Err(missing);
        }

        let mut slot_to_node_id = BTreeMap::new();
        for node in &self.nodes {
            let concrete_id = format!("{instance_prefix}_{}", node.slot_id);
            if SymbolId::parse(&concrete_id).is_err() {
                return Err(vec![recipe_error(
                    "project_model.recipe.id_overflow",
                    &concrete_id,
                    "a valid symbol id within 64 bytes",
                )]);
            }
            slot_to_node_id.insert(node.slot_id.clone(), concrete_id);
        }

        let mut drafts = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let node_id = slot_to_node_id[&node.slot_id].clone();
            let display_name =
                interpolate_template(&node.display_name, &resolved_params, &slot_to_node_id);
            let prompt =
                interpolate_template(&node.prompt_template, &resolved_params, &slot_to_node_id);

            let incoming: Vec<&RecipeEdgeTemplate> = self
                .edges
                .iter()
                .filter(|e| e.to_slot == node.slot_id)
                .collect();

            let mut xml = String::new();
            xml.push_str(&format!(
                "<{} id=\"{}\" name=\"{}\">\n",
                node.kind,
                escape_xml_attribute(&node_id),
                escape_xml_attribute(&display_name)
            ));

            xml.push_str("  <params");
            let mut attributes = BTreeMap::new();
            if let Some(provider) = node.provider.as_deref() {
                attributes.insert("provider", provider.to_owned());
            }
            if let Some(model) = node.model.as_deref() {
                attributes.insert("model", model.to_owned());
            }
            for (key, value) in &node.params {
                let resolved = interpolate_template(value, &resolved_params, &slot_to_node_id);
                attributes.insert(key.as_str(), resolved);
            }
            for (key, value) in attributes {
                xml.push_str(&format!(" {}=\"{}\"", key, escape_xml_attribute(&value)));
            }
            xml.push_str(" />\n");

            if !incoming.is_empty() {
                xml.push_str("  <inputs>\n");
                for edge in incoming {
                    let from_id = &slot_to_node_id[&edge.from_slot];
                    let target = match edge.from_selector.as_deref() {
                        Some(selector) if !selector.is_empty() => {
                            format!("{from_id}#{selector}")
                        }
                        _ => from_id.clone(),
                    };
                    xml.push_str(&format!(
                        "    <ref role=\"{}\" target=\"{}\" />\n",
                        escape_xml_attribute(&edge.role),
                        escape_xml_attribute(&target)
                    ));
                }
                xml.push_str("  </inputs>\n");
            }

            xml.push_str(&format!(
                "  <prompt>{}</prompt>\n",
                escape_xml_text(&prompt)
            ));
            xml.push_str(&format!("</{}>\n", node.kind));

            drafts.push(InstantiatedNodeDraft {
                relative_path: format!("canvases/main/nodes/{node_id}.xml"),
                node_id,
                xml_content: xml,
                canvas_x: origin_x + node.offset_x,
                canvas_y: origin_y + node.offset_y,
            });
        }

        Ok(InstantiatedSubgraph {
            recipe_id: self.id.clone(),
            nodes: drafts,
            slot_to_node_id,
        })
    }
}

fn interpolate_template(
    template: &str,
    params: &BTreeMap<String, String>,
    slots: &BTreeMap<String, String>,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open..];
        if after_open.starts_with("{{{") {
            out.push('{');
            rest = &after_open[1..];
            continue;
        }
        let body = &after_open[2..];
        if let Some(close) = body.find("}}") {
            let key = &body[..close];
            if let Some(value) = params.get(key) {
                out.push_str(value);
                rest = &body[close + 2..];
                continue;
            }
            if let Some(slot) = key.strip_prefix("slot:")
                && let Some(concrete) = slots.get(slot)
            {
                out.push_str(concrete);
                rest = &body[close + 2..];
                continue;
            }
        }
        out.push_str("{{");
        rest = body;
    }
    out.push_str(rest);
    out
}

fn has_cycle(nodes: &[RecipeNodeTemplate], edges: &[RecipeEdgeTemplate]) -> bool {
    let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut indegree: BTreeMap<&str, usize> = nodes
        .iter()
        .map(|node| (node.slot_id.as_str(), 0usize))
        .collect();
    for edge in edges {
        if edge.from_slot == edge.to_slot
            || !indegree.contains_key(edge.from_slot.as_str())
            || !indegree.contains_key(edge.to_slot.as_str())
        {
            continue;
        }
        adjacency
            .entry(edge.from_slot.as_str())
            .or_default()
            .push(edge.to_slot.as_str());
        if let Some(degree) = indegree.get_mut(edge.to_slot.as_str()) {
            *degree = degree.saturating_add(1);
        }
    }
    let mut ready: Vec<&str> = indegree
        .iter()
        .filter_map(|(slot, degree)| (*degree == 0).then_some(*slot))
        .collect();
    let mut visited = 0usize;
    while let Some(slot) = ready.pop() {
        visited += 1;
        for next in adjacency.get(slot).into_iter().flatten() {
            if let Some(degree) = indegree.get_mut(next) {
                *degree = degree.saturating_sub(1);
                if *degree == 0 {
                    ready.push(next);
                }
            }
        }
    }
    visited < indegree.len()
}

fn recipe_error(code: &'static str, field: &str, expected: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::new(code),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field(field)
    .with_expected(expected)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentShotAnchor {
    pub doc_path: String,
    pub heading: String,
    pub byte_range: Range<usize>,
    pub linked_nodes: Vec<NodeKey>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptCanvasLinkIndex {
    anchors: Vec<DocumentShotAnchor>,
    node_to_anchors: BTreeMap<NodeKey, Vec<usize>>,
}

impl ScriptCanvasLinkIndex {
    pub fn build(snapshot: &SemanticSnapshot) -> Self {
        let documents = document_links(snapshot);
        let nodes = generation_node_links(snapshot);
        build_link_index(&documents, &nodes)
    }

    pub fn from_anchors(anchors: Vec<DocumentShotAnchor>) -> Self {
        let mut index = Self::default();
        for anchor in anchors {
            let anchor_index = index.anchors.len();
            for node in &anchor.linked_nodes {
                index
                    .node_to_anchors
                    .entry(node.clone())
                    .or_default()
                    .push(anchor_index);
            }
            index.anchors.push(anchor);
        }
        index
    }

    pub fn anchors(&self) -> &[DocumentShotAnchor] {
        &self.anchors
    }

    pub fn nodes_for_cursor(&self, doc_path: &str, byte_offset: usize) -> Vec<&NodeKey> {
        self.anchors
            .iter()
            .rev()
            .find(|anchor| {
                anchor.doc_path == doc_path
                    && byte_offset >= anchor.byte_range.start
                    && byte_offset <= anchor.byte_range.end
            })
            .map(|anchor| anchor.linked_nodes.iter().collect())
            .unwrap_or_default()
    }

    pub fn anchors_for_node(&self, node: &NodeKey) -> Vec<&DocumentShotAnchor> {
        self.node_to_anchors
            .get(node)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&index| self.anchors.get(index))
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DocumentAnchorSpec {
    target: String,
    heading: String,
    byte_range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NodeLinkSpec {
    node: NodeKey,
    targets: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DocumentLinkState {
    revision: String,
    anchors: Vec<DocumentAnchorSpec>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NodeLinkState {
    revision: String,
    links: Vec<NodeLinkSpec>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalScriptCanvasIndex {
    documents: BTreeMap<String, DocumentLinkState>,
    nodes: BTreeMap<String, NodeLinkState>,
    link_index: ScriptCanvasLinkIndex,
}

impl IncrementalScriptCanvasIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_snapshot(snapshot: &SemanticSnapshot) -> Self {
        let mut index = Self::default();
        index.update_snapshot(snapshot);
        index
    }

    pub fn update_snapshot(&mut self, snapshot: &SemanticSnapshot) -> bool {
        let mut document_revisions = BTreeMap::new();
        let mut node_revisions = BTreeMap::new();
        for row in snapshot.symbols() {
            match row.category() {
                SymbolCategory::Document | SymbolCategory::Section => {
                    document_revisions
                        .entry(row.file().to_owned())
                        .or_insert_with(|| row.revision().to_owned());
                }
                SymbolCategory::GenerationNode => {
                    node_revisions
                        .entry(row.file().to_owned())
                        .or_insert_with(|| row.revision().to_owned());
                }
                SymbolCategory::Project
                | SymbolCategory::Entity
                | SymbolCategory::Variant
                | SymbolCategory::Media
                | SymbolCategory::TimeMarker => {}
            }
        }
        let mut changed = false;
        self.documents.retain(|path, _| {
            let keep = document_revisions.contains_key(path);
            changed |= !keep;
            keep
        });
        for (path, revision) in &document_revisions {
            let stale = self
                .documents
                .get(path)
                .is_none_or(|state| &state.revision != revision);
            if stale {
                self.documents.insert(
                    path.clone(),
                    DocumentLinkState {
                        revision: revision.clone(),
                        anchors: document_anchor_specs(snapshot, path),
                    },
                );
                changed = true;
            }
        }
        self.nodes.retain(|path, _| {
            let keep = node_revisions.contains_key(path);
            changed |= !keep;
            keep
        });
        for (path, revision) in &node_revisions {
            let stale = self
                .nodes
                .get(path)
                .is_none_or(|state| &state.revision != revision);
            if stale {
                self.nodes.insert(
                    path.clone(),
                    NodeLinkState {
                        revision: revision.clone(),
                        links: node_link_specs(snapshot, path),
                    },
                );
                changed = true;
            }
        }
        if changed {
            let documents = self
                .documents
                .iter()
                .map(|(path, state)| (path.clone(), state.anchors.clone()))
                .collect();
            let nodes = self
                .nodes
                .iter()
                .map(|(path, state)| (path.clone(), state.links.clone()))
                .collect();
            self.link_index = build_link_index(&documents, &nodes);
        }
        changed
    }

    pub fn anchors(&self) -> &[DocumentShotAnchor] {
        self.link_index.anchors()
    }

    pub fn cursor_anchor(&self, path: &str, offset: usize) -> Option<&DocumentShotAnchor> {
        let anchors = self
            .link_index
            .anchors()
            .iter()
            .filter(|anchor| anchor.doc_path == path)
            .collect::<Vec<_>>();
        let partition_index = anchors.partition_point(|anchor| anchor.byte_range.start <= offset);
        let candidate_index = partition_index.checked_sub(1)?;
        let candidate = anchors.get(candidate_index)?;
        (offset <= candidate.byte_range.end).then_some(*candidate)
    }

    pub fn nodes_for_cursor(&self, path: &str, offset: usize) -> Vec<&NodeKey> {
        self.cursor_anchor(path, offset)
            .map(|anchor| anchor.linked_nodes.iter().collect())
            .unwrap_or_default()
    }

    pub fn anchors_for_document(&self, path: &str) -> Vec<&DocumentShotAnchor> {
        self.link_index
            .anchors()
            .iter()
            .filter(|anchor| anchor.doc_path == path)
            .collect()
    }

    pub fn first_anchor_for_document(&self, path: &str) -> Option<&DocumentShotAnchor> {
        self.link_index
            .anchors()
            .iter()
            .find(|anchor| anchor.doc_path == path)
    }

    pub fn first_document_path(&self) -> Option<&str> {
        self.documents.keys().next().map(String::as_str)
    }

    pub fn anchors_for_node(&self, node: &NodeKey) -> Vec<&DocumentShotAnchor> {
        self.link_index.anchors_for_node(node)
    }

    pub fn to_link_index(&self) -> ScriptCanvasLinkIndex {
        self.link_index.clone()
    }
}

fn build_link_index(
    documents: &BTreeMap<String, Vec<DocumentAnchorSpec>>,
    nodes: &BTreeMap<String, Vec<NodeLinkSpec>>,
) -> ScriptCanvasLinkIndex {
    let mut nodes_by_target: BTreeMap<String, Vec<NodeKey>> = BTreeMap::new();
    for links in nodes.values() {
        for link in links {
            for target in &link.targets {
                let entries = nodes_by_target.entry(target.clone()).or_default();
                if !entries.contains(&link.node) {
                    entries.push(link.node.clone());
                }
            }
        }
    }
    let mut anchors = Vec::new();
    let mut node_to_anchors: BTreeMap<NodeKey, Vec<usize>> = BTreeMap::new();
    for linked_nodes in nodes_by_target.values_mut() {
        linked_nodes.sort();
        linked_nodes.dedup();
    }
    for (doc_path, document_anchors) in documents {
        for spec in document_anchors {
            let Some(linked_nodes) = nodes_by_target.get(&spec.target) else {
                continue;
            };
            if linked_nodes.is_empty() {
                continue;
            }
            let anchor_index = anchors.len();
            for node in linked_nodes {
                node_to_anchors
                    .entry(node.clone())
                    .or_default()
                    .push(anchor_index);
            }
            anchors.push(DocumentShotAnchor {
                doc_path: doc_path.clone(),
                heading: spec.heading.clone(),
                byte_range: spec.byte_range.clone(),
                linked_nodes: linked_nodes.clone(),
            });
        }
    }
    ScriptCanvasLinkIndex {
        anchors,
        node_to_anchors,
    }
}

fn document_links(snapshot: &SemanticSnapshot) -> BTreeMap<String, Vec<DocumentAnchorSpec>> {
    let mut files = BTreeSet::new();
    for row in snapshot.symbols() {
        if matches!(
            row.category(),
            SymbolCategory::Document | SymbolCategory::Section
        ) {
            files.insert(row.file().to_owned());
        }
    }
    files
        .into_iter()
        .map(|path| {
            let anchors = document_anchor_specs(snapshot, &path);
            (path, anchors)
        })
        .filter(|(_, anchors)| !anchors.is_empty())
        .collect()
}

fn document_anchor_specs(snapshot: &SemanticSnapshot, path: &str) -> Vec<DocumentAnchorSpec> {
    let Some(text) = snapshot.text(path) else {
        return Vec::new();
    };
    let mut rows = rows_for_file(snapshot, path)
        .into_iter()
        .filter(|row| {
            matches!(
                row.category(),
                SymbolCategory::Document | SymbolCategory::Section
            )
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| match row.category() {
        SymbolCategory::Document => (0usize, 0usize),
        SymbolCategory::Section => (1, row.definition().start),
        SymbolCategory::Project
        | SymbolCategory::Entity
        | SymbolCategory::Variant
        | SymbolCategory::Media
        | SymbolCategory::GenerationNode
        | SymbolCategory::TimeMarker => (2, 0),
    });
    let section_starts = rows
        .iter()
        .filter(|row| row.category() == SymbolCategory::Section)
        .map(|row| heading_line_start(text, row.definition()))
        .collect::<Vec<_>>();
    let mut section_index = 0usize;
    let mut anchors = Vec::new();
    for row in rows {
        match row.category() {
            SymbolCategory::Document => anchors.push(DocumentAnchorSpec {
                target: row.address().to_owned(),
                heading: row.display_name().to_owned(),
                byte_range: 0..text.len(),
            }),
            SymbolCategory::Section => {
                let start = section_starts.get(section_index).copied().unwrap_or(0);
                section_index = section_index.saturating_add(1);
                let end = section_starts
                    .get(section_index)
                    .copied()
                    .unwrap_or(text.len())
                    .max(start);
                anchors.push(DocumentAnchorSpec {
                    target: row.address().to_owned(),
                    heading: row.display_name().to_owned(),
                    byte_range: start..end,
                });
            }
            SymbolCategory::Project
            | SymbolCategory::Entity
            | SymbolCategory::Variant
            | SymbolCategory::Media
            | SymbolCategory::GenerationNode
            | SymbolCategory::TimeMarker => {}
        }
    }
    anchors
}

fn generation_node_links(snapshot: &SemanticSnapshot) -> BTreeMap<String, Vec<NodeLinkSpec>> {
    let mut links = BTreeMap::new();
    for row in snapshot.generation_nodes() {
        links
            .entry(row.file().to_owned())
            .or_insert_with(Vec::new)
            .push(node_link_spec(snapshot, row));
    }
    links
}

fn node_link_specs(snapshot: &SemanticSnapshot, path: &str) -> Vec<NodeLinkSpec> {
    rows_for_file(snapshot, path)
        .into_iter()
        .filter(|row| row.category() == SymbolCategory::GenerationNode)
        .map(|row| node_link_spec(snapshot, row))
        .collect()
}

fn node_link_spec(snapshot: &SemanticSnapshot, row: &SymbolRow) -> NodeLinkSpec {
    let mut targets = BTreeSet::new();
    if let Some(usages) = snapshot.file_usages.get(row.file()) {
        for usage in usages {
            if !matches!(usage.origin(), UsageOrigin::Prompt | UsageOrigin::Input)
                || !usage.scope().is_global()
            {
                continue;
            }
            let Some(target_row) = snapshot.rows.get(usage.resolved_address()) else {
                continue;
            };
            if matches!(
                target_row.category(),
                SymbolCategory::Document | SymbolCategory::Section
            ) {
                targets.insert(target_row.address().to_owned());
            }
        }
    }
    NodeLinkSpec {
        node: NodeKey::new(row.scope().clone(), row.root().clone()),
        targets,
    }
}

fn rows_for_file<'a>(snapshot: &'a SemanticSnapshot, path: &str) -> Vec<&'a SymbolRow> {
    snapshot
        .rows_by_file
        .get(path)
        .into_iter()
        .flatten()
        .filter_map(|address| snapshot.rows.get(address))
        .collect()
}

fn heading_line_start(text: &str, definition: &Range<usize>) -> usize {
    let position = definition.start.min(text.len());
    text.get(..position)
        .and_then(|prefix| prefix.rfind('\n'))
        .map_or(0, |index| index.saturating_add(1))
}

pub fn plan_reverse_script_link(
    snapshot: &SemanticSnapshot,
    doc_path: &str,
    reference_range: Range<usize>,
) -> Result<Vec<FileTextEdits>, Diagnostic> {
    let Some(file) = snapshot.files.get(doc_path) else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range,
            "",
            "path",
            "an open document",
        ));
    };
    if !file.valid {
        return Err(plan_error(
            DiagnosticCode::INVALID_MARKDOWN.as_str(),
            reference_range,
            &file.revision,
            "markdown",
            "a valid document",
        ));
    }
    let Some(text) = snapshot.text(doc_path) else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range,
            &file.revision,
            "path",
            "an open document",
        ));
    };
    if reference_range.start > reference_range.end || reference_range.end > text.len() {
        return Err(plan_error(
            DiagnosticCode::INVALID_SCHEMA.as_str(),
            reference_range,
            &file.revision,
            "reference",
            "a reference range inside the document",
        ));
    }
    let Some(raw_usage) = snapshot
        .raw_usages
        .get(doc_path)
        .and_then(|usages| {
            usages
                .iter()
                .find(|usage| usage.range == reference_range)
        })
    else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range,
            &file.revision,
            "reference",
            "a document reference at the requested range",
        ));
    };
    if !text
        .get(reference_range.clone())
        .is_some_and(|source| source.starts_with("@{") && source.ends_with('}'))
    {
        return Err(plan_error(
            DiagnosticCode::INVALID_SCHEMA.as_str(),
            reference_range,
            &file.revision,
            "reference",
            "a braced reference",
        ));
    }
    let node = reverse_link_node(snapshot, &raw_usage.target, &reference_range, &file.revision)?;
    let target = reverse_link_target(snapshot, doc_path, &reference_range, &file.revision)?;
    let mut files = vec![FileTextEdits {
        path: doc_path.to_owned(),
        revision: file.revision.clone(),
        edits: vec![TextEdit::new(reference_range.clone(), String::new())],
    }];
    if node_references(snapshot, &node, &target) {
        return Ok(files);
    }
    let Some(row) = snapshot.row_in_scope(node.scope(), node.id().as_str()) else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range,
            &file.revision,
            "id",
            "a generation node",
        ));
    };
    let Some(node_text) = snapshot.text(row.file()) else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range,
            &file.revision,
            "path",
            "an open generation node",
        ));
    };
    let insertion = prompt_insertion_point(row, node_text).ok_or_else(|| {
        plan_error(
            DiagnosticCode::INVALID_SCHEMA.as_str(),
            reference_range.clone(),
            &file.revision,
            "prompt",
            "a generation node prompt",
        )
    })?;
    let prompt_start = row
        .details
        .prompt_ranges
        .first()
        .map_or(insertion, |range| range.start);
    let prompt_text = node_text
        .get(prompt_start..insertion)
        .unwrap_or_default();
    let reference = escape_xml_text(&format!("@{{{target}}}"));
    let addition = if prompt_text.is_empty() || prompt_text.ends_with(char::is_whitespace) {
        reference
    } else {
        format!(" {reference}")
    };
    files.push(FileTextEdits {
        path: row.file().to_owned(),
        revision: row.revision().to_owned(),
        edits: vec![TextEdit::new(insertion..insertion, addition)],
    });
    Ok(files)
}

fn reverse_link_node(
    snapshot: &SemanticSnapshot,
    target: &crate::contracts::Target,
    reference_range: &Range<usize>,
    revision: &str,
) -> Result<NodeKey, Diagnostic> {
    let Some(root) = target.root() else {
        return Err(plan_error(
            "project_model.ref.root_missing",
            reference_range.clone(),
            revision,
            "id",
            "a generation node reference",
        ));
    };
    if let Ok(resolved) =
        crate::compiler::resolve_internal_in_scope(snapshot, &SymbolScope::Global, target)
    {
        if resolved.category() != SymbolCategory::GenerationNode {
            return Err(plan_error(
                DiagnosticCode::INVALID_SCHEMA.as_str(),
                reference_range.clone(),
                revision,
                "id",
                "a generation node reference",
            ));
        }
        return Ok(NodeKey::new(resolved.scope().clone(), root.clone()));
    }
    let candidates = snapshot
        .generation_nodes()
        .filter(|row| row.root() == root)
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [] => Err(plan_error(
            "project_model.ref.root_missing",
            reference_range.clone(),
            revision,
            "id",
            "a generation node reference",
        )),
        [row] => Ok(NodeKey::new(row.scope().clone(), row.root().clone())),
        rows => {
            let mut diagnostic = Diagnostic::new(
                DiagnosticCode::new("project_model.ref.root_ambiguous"),
                Severity::Error,
                reference_range.clone(),
                revision.to_owned(),
            )
            .with_field("id");
            for row in rows {
                diagnostic = diagnostic.with_related(RelatedLocation::in_file(
                    row.file().to_owned(),
                    row.definition().clone(),
                    row.revision().to_owned(),
                ));
            }
            Err(diagnostic)
        }
    }
}

fn reverse_link_target(
    snapshot: &SemanticSnapshot,
    doc_path: &str,
    reference_range: &Range<usize>,
    revision: &str,
) -> Result<String, Diagnostic> {
    let rows = rows_for_file(snapshot, doc_path);
    let Some(document) = rows
        .iter()
        .find(|row| row.category() == SymbolCategory::Document)
    else {
        return Err(plan_error(
            DiagnosticCode::INVALID_MARKDOWN.as_str(),
            reference_range.clone(),
            revision,
            "front_matter",
            "a document root",
        ));
    };
    let target = rows
        .iter()
        .filter(|row| row.category() == SymbolCategory::Section)
        .filter(|row| {
            row.section_body().is_some_and(|body| {
                body.start <= reference_range.start && reference_range.end <= body.end
            })
        })
        .max_by_key(|row| row.definition().start)
        .map_or_else(
            || document.address().to_owned(),
            |row| row.address().to_owned(),
        );
    Ok(target)
}

fn node_references(snapshot: &SemanticSnapshot, node: &NodeKey, target: &str) -> bool {
    let Some(row) = snapshot.row_in_scope(node.scope(), node.id().as_str()) else {
        return false;
    };
    snapshot.file_usages.get(row.file()).is_some_and(|usages| {
        usages.iter().any(|usage| {
            matches!(usage.origin(), UsageOrigin::Prompt | UsageOrigin::Input)
                && usage.scope().is_global()
                && usage.resolved_address() == target
        })
    })
}

fn prompt_insertion_point(row: &SymbolRow, text: &str) -> Option<usize> {
    if let Some(range) = row.details.prompt_ranges.last() {
        return Some(range.end.min(text.len()));
    }
    let open = text.find("<prompt")?;
    let tag = text.get(open..)?;
    let offset = tag.find('>')?;
    Some(open.saturating_add(offset).saturating_add(1).min(text.len()))
}

fn plan_error(
    code: &'static str,
    range: Range<usize>,
    revision: &str,
    field: &str,
    expected: &str,
) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::new(code),
        Severity::Error,
        range,
        revision.to_owned(),
    )
    .with_field(field)
    .with_expected(expected)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::compiler::{parse_source, update_snapshot};
    use crate::contracts::{
        CreativeDefaults, FileDelta, MarkdownAnchor, MarkdownField, MarkdownFrontMatter,
        MarkdownHeading, MarkdownSourceView, SemanticUpdate, SourceFile,
    };

    use super::*;

    #[test]
    fn recipe_instantiates_parameterized_subgraph_with_edges() {
        let recipe = SubgraphRecipe {
            id: "cine_i2v".into(),
            name: "Cinematic I2V".into(),
            description: "Key image to video pipeline".into(),
            params: vec![RecipeParamSpec {
                key: "hero".into(),
                label: "Hero".into(),
                kind: RecipeParamKind::EntityRef,
                required: true,
                default_value: None,
                choices: Vec::new(),
            }],
            nodes: vec![
                RecipeNodeTemplate {
                    slot_id: "keyframe".into(),
                    display_name: "Keyframe {{hero}}".into(),
                    kind: "image-gen".into(),
                    provider: Some("google".into()),
                    model: Some("imagen".into()),
                    prompt_template: "Close-up of @{{{hero}}} in rain".into(),
                    params: BTreeMap::from([("aspect-ratio".into(), "16:9".into())]),
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
                RecipeNodeTemplate {
                    slot_id: "video".into(),
                    display_name: "Video {{hero}}".into(),
                    kind: "video-gen".into(),
                    provider: Some("seedance".into()),
                    model: Some("v1".into()),
                    prompt_template: "Animate @{{{slot:keyframe}}} with subtle rain".into(),
                    params: BTreeMap::new(),
                    offset_x: 360.0,
                    offset_y: 0.0,
                },
            ],
            edges: vec![RecipeEdgeTemplate {
                from_slot: "keyframe".into(),
                from_selector: None,
                to_slot: "video".into(),
                role: "first-frame".into(),
            }],
        };

        let mut params = BTreeMap::new();
        params.insert("hero".into(), "char_lin".into());
        let out = recipe
            .instantiate("ep01_s03", &params, 100.0, 200.0)
            .expect("valid instantiation");

        assert_eq!(out.nodes.len(), 2);
        assert_eq!(out.nodes[0].node_id, "ep01_s03_keyframe");
        assert_eq!(out.nodes[1].node_id, "ep01_s03_video");
        assert!(
            out.nodes[0]
                .xml_content
                .contains("<params aspect-ratio=\"16:9\" model=\"imagen\" provider=\"google\" />")
        );
        assert!(
            out.nodes[1]
                .xml_content
                .contains("<ref role=\"first-frame\" target=\"ep01_s03_keyframe\" />")
        );
        assert!((out.nodes[1].canvas_x - 460.0).abs() < 0.01);

        let parsed = crate::schema::parse_generation_node(&out.nodes[1].xml_content, "rev-1");
        assert!(
            parsed.diagnostics().is_empty(),
            "{:?}",
            parsed.diagnostics()
        );
        let node = parsed.value().expect("generated node parses");
        assert_eq!(node.inputs().len(), 1);
        assert_eq!(node.inputs()[0].role(), "first-frame");
        assert_eq!(node.inputs()[0].target(), "ep01_s03_keyframe");
        assert_eq!(
            node.prompt(),
            "Animate @{ep01_s03_keyframe} with subtle rain"
        );
    }

    #[test]
    fn recipe_rejects_a_cyclic_slot_graph() {
        let recipe = SubgraphRecipe {
            id: "cycle".into(),
            name: "Cycle".into(),
            description: String::new(),
            params: Vec::new(),
            nodes: vec![
                RecipeNodeTemplate {
                    slot_id: "first".into(),
                    display_name: "First".into(),
                    kind: "image-gen".into(),
                    provider: None,
                    model: None,
                    prompt_template: "first".into(),
                    params: BTreeMap::new(),
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
                RecipeNodeTemplate {
                    slot_id: "second".into(),
                    display_name: "Second".into(),
                    kind: "image-gen".into(),
                    provider: None,
                    model: None,
                    prompt_template: "second".into(),
                    params: BTreeMap::new(),
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
            ],
            edges: vec![
                RecipeEdgeTemplate {
                    from_slot: "first".into(),
                    from_selector: None,
                    to_slot: "second".into(),
                    role: "reference-image".into(),
                },
                RecipeEdgeTemplate {
                    from_slot: "second".into(),
                    from_selector: None,
                    to_slot: "first".into(),
                    role: "reference-image".into(),
                },
            ],
        };

        let errors = recipe.validate().expect_err("cycle must be rejected");
        assert!(
            errors
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "project_model.recipe.cycle")
        );
    }

    #[test]
    fn script_canvas_link_index_maps_nodes_referencing_sections_and_doc_root() {
        let snapshot = snapshot_with(vec![
            script_delta(
                "docs/ep01.md",
                "script",
                "# Shot 1 {#s01}\nOpening.\n\n# Shot 2 {#s02}\nCut.\n",
            ),
            node_delta(
                "canvases/main/nodes/shot_01.xml",
                "shot_01",
                "Use @{script/s01}.",
            ),
            node_delta(
                "canvases/main/nodes/shot_02.xml",
                "shot_02",
                "Later @{script/s02} and @{script}.",
            ),
        ]);
        let index = ScriptCanvasLinkIndex::build(&snapshot);
        let canvas = SymbolScope::Canvas(SymbolId::parse("main").expect("canvas id"));
        let shot_01 = NodeKey::new(canvas.clone(), SymbolId::parse("shot_01").expect("node id"));
        let shot_02 = NodeKey::new(canvas, SymbolId::parse("shot_02").expect("node id"));
        let text = snapshot.text("docs/ep01.md").expect("script text");

        let shot_one = text.find("# Shot 1").expect("first heading");
        assert_eq!(
            index.nodes_for_cursor("docs/ep01.md", shot_one),
            vec![&shot_01]
        );
        let shot_two = text.find("# Shot 2").expect("second heading");
        assert_eq!(
            index.nodes_for_cursor("docs/ep01.md", shot_two),
            vec![&shot_02]
        );
        let anchors = index.anchors_for_node(&shot_01);
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].heading, "Shot 1");
        assert_eq!(anchors[0].byte_range.start, shot_one);
        let root_anchors = index.anchors_for_node(&shot_02);
        assert_eq!(root_anchors.len(), 2);
        assert_eq!(root_anchors[0].heading, "script");
        assert_eq!(root_anchors[1].heading, "Shot 2");
    }

    fn assert_incremental_matches_full(
        incremental: &IncrementalScriptCanvasIndex,
        snapshot: &SemanticSnapshot,
    ) {
        let full = ScriptCanvasLinkIndex::build(snapshot);
        assert_eq!(incremental.to_link_index(), full);
        let document_paths = snapshot
            .symbols()
            .filter(|row| row.category() == SymbolCategory::Document)
            .map(|row| row.file().to_owned())
            .collect::<BTreeSet<_>>();
        for document_path in document_paths {
            let Some(content) = snapshot.text(&document_path) else {
                continue;
            };
            for offset in 0..=content.len() {
                assert_eq!(
                    incremental.nodes_for_cursor(&document_path, offset),
                    full.nodes_for_cursor(&document_path, offset),
                    "cursor mismatch at {document_path}:{offset}"
                );
            }
        }
        for row in snapshot.generation_nodes() {
            let key = NodeKey::new(row.scope().clone(), row.root().clone());
            assert_eq!(
                incremental.anchors_for_node(&key),
                full.anchors_for_node(&key),
                "node anchors mismatch for {key}"
            );
        }
    }

    #[test]
    fn incremental_script_canvas_index_matches_full_build_across_edits_and_node_changes() {
        let first = snapshot_with(vec![
            script_delta(
                "docs/ep01.md",
                "script",
                "# Shot 1 {#s01}\nOpening.\n\n# Shot 2 {#s02}\nCut.\n",
            ),
            script_delta(
                "docs/ep02.md",
                "side",
                "# Scene A {#a}\nScene.\n",
            ),
            node_delta(
                "canvases/main/nodes/shot_01.xml",
                "shot_01",
                "Use @{script/s01}.",
            ),
            node_delta(
                "canvases/main/nodes/shot_02.xml",
                "shot_02",
                "Later @{script/s02}.",
            ),
        ]);
        let mut incremental = IncrementalScriptCanvasIndex::from_snapshot(&first);
        assert_incremental_matches_full(&incremental, &first);

        let second = update_snapshot(
            Some(&first),
            SemanticUpdate::new()
                .with_file(script_delta_rev(
                    "docs/ep01.md",
                    "script",
                    "# Shot 1 {#s01}\nOpening.\n\n# Shot 2 {#s02}\nCut.\n# Shot 3 {#s03}\nHot.\n",
                    "rev-2",
                ))
                .with_file(node_delta_rev(
                    "canvases/main/nodes/shot_01.xml",
                    "shot_01",
                    "Now @{side/a}.",
                    "rev-2",
                ))
                .with_file(node_delta_rev(
                    "canvases/main/nodes/shot_03.xml",
                    "shot_03",
                    "New @{script/s03}.",
                    "rev-2",
                )),
        );
        assert!(incremental.update_snapshot(&second));
        assert_incremental_matches_full(&incremental, &second);

        let third = update_snapshot(
            Some(&second),
            SemanticUpdate::new()
                .with_file(FileDelta::remove("canvases/main/nodes/shot_02.xml".to_owned()))
                .with_file(FileDelta::remove("docs/ep02.md".to_owned())),
        );
        assert!(incremental.update_snapshot(&third));
        assert_incremental_matches_full(&incremental, &third);
        assert!(!incremental.update_snapshot(&third));
    }

    #[test]
    fn plan_reverse_script_link_moves_an_old_doc_reference_into_the_node_prompt() {
        let snapshot = snapshot_with(vec![
            script_delta(
                "docs/script.md",
                "script",
                "# Shot 1 {#s01}\n@{shot} stays.\n",
            ),
            node_delta(
                "canvases/main/nodes/shot.xml",
                "shot",
                "continues",
            ),
        ]);
        let doc = snapshot.text("docs/script.md").expect("script text");
        let start = doc.find("@{shot}").expect("reference");
        let reference_range = start..start + "@{shot}".len();
        let files = plan_reverse_script_link(&snapshot, "docs/script.md", reference_range.clone())
            .expect("reverse link plan");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path(), "docs/script.md");
        assert_eq!(files[0].revision(), "rev-1");
        assert_eq!(files[0].edits().len(), 1);
        assert_eq!(files[0].edits()[0].range(), &reference_range);
        assert_eq!(files[0].edits()[0].replacement(), "");
        assert_eq!(files[1].path(), "canvases/main/nodes/shot.xml");
        assert_eq!(files[1].revision(), "rev-1");
        assert_eq!(files[1].edits().len(), 1);
        let node = snapshot
            .text("canvases/main/nodes/shot.xml")
            .expect("node text");
        assert_eq!(
            files[1].edits()[0].range(),
            &(node.find("</prompt>").expect("prompt close")..node.find("</prompt>").expect("prompt close"))
        );
        assert_eq!(files[1].edits()[0].replacement(), " @{script/s01}");
    }

    #[test]
    fn plan_reverse_script_link_skips_the_node_edit_when_the_section_is_already_linked() {
        let snapshot = snapshot_with(vec![
            script_delta(
                "docs/script.md",
                "script",
                "# Shot 1 {#s01}\n@{shot} stays.\n",
            ),
            node_delta(
                "canvases/main/nodes/shot.xml",
                "shot",
                "continues @{script/s01}",
            ),
        ]);
        let doc = snapshot.text("docs/script.md").expect("script text");
        let start = doc.find("@{shot}").expect("reference");
        let files = plan_reverse_script_link(
            &snapshot,
            "docs/script.md",
            start..start + "@{shot}".len(),
        )
        .expect("reverse link plan");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "docs/script.md");
    }

    #[test]
    fn plan_reverse_script_link_uses_the_doc_root_outside_anchored_sections() {
        let snapshot = snapshot_with(vec![
            script_delta(
                "docs/script.md",
                "script",
                "@{shot} opens the scene.\n\n# Shot 1 {#s01}\nBody.\n",
            ),
            node_delta(
                "canvases/main/nodes/shot.xml",
                "shot",
                "",
            ),
        ]);
        let doc = snapshot.text("docs/script.md").expect("script text");
        let start = doc.find("@{shot}").expect("reference");
        let files = plan_reverse_script_link(
            &snapshot,
            "docs/script.md",
            start..start + "@{shot}".len(),
        )
        .expect("reverse link plan");
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].edits()[0].replacement(), "@{script}");
        let node = snapshot.text("canvases/main/nodes/shot.xml").expect("node text");
        assert_eq!(
            files[1].edits()[0].range().start,
            node.find("<prompt>").expect("prompt open") + "<prompt>".len()
        );
    }

    fn source(path: &str, text: &str, revision: &str) -> SourceFile {
        SourceFile::new(
            path.to_owned(),
            revision.to_owned(),
            Arc::from(text.as_bytes()),
        )
    }

    fn snapshot_with(files: Vec<FileDelta>) -> SemanticSnapshot {
        let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
        for file in files {
            update = update.with_file(file);
        }
        update_snapshot(None, update)
    }

    fn range_after(text: &str, prefix: &str, value: &str) -> Range<usize> {
        let start = text
            .find(&format!("{prefix}{value}"))
            .expect("the fixture contains the value")
            + prefix.len();
        start..start + value.len()
    }

    fn script_delta(path: &str, doc_id: &str, body: &str) -> FileDelta {
        script_delta_rev(path, doc_id, body, "rev-1")
    }

    fn script_delta_rev(
        path: &str,
        doc_id: &str,
        body: &str,
        revision: &str,
    ) -> FileDelta {
        let text = format!("---\nid: {doc_id}\nkind: script\nname: {doc_id}\n---\n\n{body}");
        let front_matter = MarkdownFrontMatter::new()
            .with_id(MarkdownField::new(
                doc_id,
                range_after(&text, "id: ", doc_id),
            ))
            .with_kind(MarkdownField::new(
                "script",
                range_after(&text, "kind: ", "script"),
            ))
            .with_name(MarkdownField::new(
                doc_id,
                range_after(&text, "name: ", doc_id),
            ));
        let body_start = text.find(body).expect("fixture contains the body");
        let mut parsed_headings = Vec::new();
        let mut offset = 0usize;
        for line in body.split_inclusive('\n') {
            let line_start = body_start + offset;
            let line_body = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            if let Some(rest) = line_body.strip_prefix("# ") {
                let line_len = line_body.len();
                let visible_end = if let Some(anchor_start) = rest.find("{#") {
                    let token = &rest[anchor_start..];
                    let anchor_range =
                        line_start + 2 + anchor_start..line_start + 2 + anchor_start + token.len();
                    let id = token
                        .strip_prefix("{#")
                        .and_then(|value| value.strip_suffix('}'))
                        .expect("fixture anchor id");
                    let id_range = anchor_range.start + 2..anchor_range.end - 1;
                    let text_end = line_start + 2 + anchor_start.saturating_sub(1);
                    Some((id.to_owned(), anchor_range, id_range, line_start + 2..text_end))
                } else {
                    None
                };
                let (anchor_id, anchor_range, id_range, text_range) = match visible_end {
                    Some((id, anchor_range, id_range, text_range)) => {
                        (Some(id), Some(anchor_range), Some(id_range), text_range)
                    }
                    None => (None, None, None, line_start + 2..line_start + 2 + rest.len()),
                };
                parsed_headings.push((
                    line_start,
                    line_start..line_start + line_len,
                    text_range,
                    anchor_id,
                    anchor_range,
                    id_range,
                ));
            }
            offset += line.len();
        }
        let headings = parsed_headings
            .iter()
            .enumerate()
            .map(|(index, (start, range, text_range, anchor_id, anchor_range, id_range))| {
                let end = parsed_headings
                    .get(index + 1)
                    .map_or(text.len(), |(next_start, ..)| *next_start);
                let anchor = anchor_id.as_ref().map(|id| {
                    MarkdownAnchor::new(
                        id.clone(),
                        anchor_range.clone().expect("anchor range"),
                        id_range.clone().expect("anchor id range"),
                    )
                });
                MarkdownHeading::new(
                    1,
                    range.clone(),
                    text_range.clone(),
                    *start..end,
                    anchor,
                )
            })
            .collect::<Vec<_>>();
        let view = MarkdownSourceView::new(revision)
            .with_front_matter(front_matter)
            .with_headings(headings)
            .with_scannable_ranges(vec![body_start..text.len()]);
        parse_source(source(path, &text, revision), Some(view))
    }

    fn node_xml(node_id: &str, prompt: &str) -> String {
        format!(
            "<image-gen id=\"{node_id}\" name=\"{node_id}\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
        )
    }

    fn node_delta(path: &str, node_id: &str, prompt: &str) -> FileDelta {
        node_delta_rev(path, node_id, prompt, "rev-1")
    }

    fn node_delta_rev(path: &str, node_id: &str, prompt: &str, revision: &str) -> FileDelta {
        parse_source(
            source(path, &node_xml(node_id, prompt), revision),
            None,
        )
    }
}
