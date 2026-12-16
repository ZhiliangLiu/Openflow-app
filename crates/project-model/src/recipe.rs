use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::contracts::{Diagnostic, DiagnosticCode, Severity, SymbolId};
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentShotAnchor {
    pub doc_path: String,
    pub heading: String,
    pub byte_range: Range<usize>,
    pub linked_nodes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptCanvasLinkIndex {
    anchors: Vec<DocumentShotAnchor>,
    node_to_anchors: BTreeMap<String, Vec<usize>>,
}

impl ScriptCanvasLinkIndex {
    pub fn build(documents: &BTreeMap<String, String>, known_nodes: &BTreeSet<String>) -> Self {
        let mut index = Self::default();
        for (doc_path, content) in documents {
            let sections = split_markdown_sections(content);
            for (heading, range) in sections {
                let slice = &content[range.clone()];
                let linked_nodes = extract_matching_refs(slice, known_nodes);
                if linked_nodes.is_empty() {
                    continue;
                }
                let anchor_idx = index.anchors.len();
                for node in &linked_nodes {
                    index
                        .node_to_anchors
                        .entry(node.clone())
                        .or_default()
                        .push(anchor_idx);
                }
                index.anchors.push(DocumentShotAnchor {
                    doc_path: doc_path.clone(),
                    heading,
                    byte_range: range,
                    linked_nodes,
                });
            }
        }
        index
    }

    pub fn anchors(&self) -> &[DocumentShotAnchor] {
        &self.anchors
    }

    pub fn nodes_for_cursor(&self, doc_path: &str, byte_offset: usize) -> Vec<&str> {
        self.anchors
            .iter()
            .rev()
            .find(|a| {
                a.doc_path == doc_path
                    && byte_offset >= a.byte_range.start
                    && byte_offset <= a.byte_range.end
            })
            .map(|a| a.linked_nodes.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    pub fn anchors_for_node(&self, node_id: &str) -> Vec<&DocumentShotAnchor> {
        self.node_to_anchors
            .get(node_id)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&idx| self.anchors.get(idx))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn split_markdown_sections(content: &str) -> Vec<(String, Range<usize>)> {
    let mut headings: Vec<(String, usize)> = Vec::new();
    let mut offset = 0usize;
    let mut active_fence: Option<(u8, usize)> = None;
    for line in content.split_inclusive('\n') {
        let line_body = line
            .strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line);
        let trimmed = line_body.trim_start();
        let fence_byte = trimmed.as_bytes().first().copied();
        if let Some((open_byte, open_len)) = active_fence {
            if fence_byte == Some(open_byte) {
                let run_len = trimmed
                    .bytes()
                    .take_while(|&byte| byte == open_byte)
                    .count();
                if run_len >= open_len && trimmed[run_len..].trim().is_empty() {
                    active_fence = None;
                }
            }
            offset += line.len();
            continue;
        }
        if matches!(fence_byte, Some(b'`' | b'~'))
            && let Some(marker) = fence_byte
        {
            let run_len = trimmed.bytes().take_while(|&byte| byte == marker).count();
            if run_len >= 3 && (marker != b'`' || !trimmed[run_len..].contains('`')) {
                active_fence = Some((marker, run_len));
                offset += line.len();
                continue;
            }
        }
        let hashes = trimmed.bytes().take_while(|&byte| byte == b'#').count();
        if (1..=6).contains(&hashes) && matches!(trimmed.as_bytes().get(hashes), Some(b' ' | b'\t'))
        {
            let title = trimmed[hashes..].trim().to_string();
            if !title.is_empty() {
                headings.push((title, offset));
            }
        }
        offset += line.len();
    }

    if headings.is_empty() {
        return vec![("Document".to_string(), 0..content.len())];
    }

    let mut sections = Vec::with_capacity(headings.len() + 1);
    if headings[0].1 > 0 {
        sections.push(("Document".to_string(), 0..headings[0].1));
    }
    for i in 0..headings.len() {
        let start = headings[i].1;
        let end = headings.get(i + 1).map(|h| h.1).unwrap_or(content.len());
        sections.push((headings[i].0.clone(), start..end));
    }
    sections
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedDocumentSection {
    heading: String,
    byte_range: Range<usize>,
    extracted_references: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalScriptCanvasIndex {
    sections_by_document: BTreeMap<String, Vec<ParsedDocumentSection>>,
    anchors_by_document: BTreeMap<String, Vec<DocumentShotAnchor>>,
    reference_to_documents: HashMap<String, BTreeSet<String>>,
    known_nodes: BTreeSet<String>,
    parsed_document_count: u64,
    resolved_document_count: u64,
}

impl IncrementalScriptCanvasIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_documents(
        documents: &BTreeMap<String, String>,
        known_nodes: &BTreeSet<String>,
    ) -> Self {
        let mut index = Self {
            known_nodes: known_nodes.clone(),
            ..Self::default()
        };
        for (document_path, content) in documents {
            index.upsert_document_with_current_nodes(document_path, content);
        }
        index
    }

    pub fn update_document(
        &mut self,
        path: &str,
        text: &str,
        known_nodes: &BTreeSet<String>,
    ) {
        if self.known_nodes != *known_nodes {
            self.update_known_nodes(known_nodes);
        }
        self.upsert_document_with_current_nodes(path, text);
    }

    pub fn remove_document(&mut self, path: &str) {
        if let Some(previous_sections) = self.sections_by_document.remove(path) {
            for section in previous_sections {
                for reference in section.extracted_references {
                    let remove_entry =
                        if let Some(documents) = self.reference_to_documents.get_mut(&reference) {
                            documents.remove(path);
                            documents.is_empty()
                        } else {
                            false
                        };
                    if remove_entry {
                        self.reference_to_documents.remove(&reference);
                    }
                }
            }
        }
        self.anchors_by_document.remove(path);
    }

    pub fn update_known_nodes(&mut self, known_nodes: &BTreeSet<String>) {
        let mut affected_documents = BTreeSet::new();
        for node_id in self.known_nodes.symmetric_difference(known_nodes) {
            if let Some(documents) = self.reference_to_documents.get(node_id) {
                for document_path in documents {
                    affected_documents.insert(document_path.clone());
                }
            }
        }
        self.known_nodes = known_nodes.clone();
        for document_path in affected_documents {
            self.resolve_document(&document_path);
        }
    }

    pub fn cursor_anchor(&self, path: &str, offset: usize) -> Option<&DocumentShotAnchor> {
        let anchors = self.anchors_by_document.get(path)?;
        let partition_index = anchors.partition_point(|anchor| anchor.byte_range.start <= offset);
        let candidate_index = partition_index.checked_sub(1)?;
        let candidate = anchors.get(candidate_index)?;
        (offset <= candidate.byte_range.end).then_some(candidate)
    }

    pub fn nodes_for_cursor(&self, path: &str, offset: usize) -> Vec<&str> {
        self.cursor_anchor(path, offset)
            .map(|anchor| anchor.linked_nodes.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    pub fn anchors_for_document(&self, path: &str) -> &[DocumentShotAnchor] {
        self.anchors_by_document
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn first_anchor_for_document(&self, path: &str) -> Option<&DocumentShotAnchor> {
        self.anchors_by_document.get(path).and_then(|anchors| anchors.first())
    }

    pub fn anchors_for_node(&self, node_id: &str) -> Vec<&DocumentShotAnchor> {
        if !self.known_nodes.contains(node_id) {
            return Vec::new();
        }
        let Some(documents) = self.reference_to_documents.get(node_id) else {
            return Vec::new();
        };
        let mut matched = Vec::new();
        for document_path in documents {
            if let Some(anchors) = self.anchors_by_document.get(document_path) {
                for anchor in anchors {
                    if anchor.linked_nodes.iter().any(|linked| linked == node_id) {
                        matched.push(anchor);
                    }
                }
            }
        }
        matched
    }

    pub fn document_paths_for_reference(&self, target: &str) -> Option<&BTreeSet<String>> {
        self.reference_to_documents.get(target)
    }

    pub fn parsed_document_count(&self) -> u64 {
        self.parsed_document_count
    }

    pub fn resolved_document_count(&self) -> u64 {
        self.resolved_document_count
    }

    pub fn to_link_index(&self) -> ScriptCanvasLinkIndex {
        let mut anchors = Vec::new();
        let mut node_to_anchors: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for document_anchors in self.anchors_by_document.values() {
            for anchor in document_anchors {
                let anchor_index = anchors.len();
                for node in &anchor.linked_nodes {
                    node_to_anchors
                        .entry(node.clone())
                        .or_default()
                        .push(anchor_index);
                }
                anchors.push(anchor.clone());
            }
        }
        ScriptCanvasLinkIndex {
            anchors,
            node_to_anchors,
        }
    }

    fn upsert_document_with_current_nodes(&mut self, path: &str, text: &str) {
        self.remove_document(path);
        let parsed_sections = parse_document_sections(text);
        self.parsed_document_count = self.parsed_document_count.saturating_add(1);
        if !parsed_sections.is_empty() {
            for section in &parsed_sections {
                for reference in &section.extracted_references {
                    self.reference_to_documents
                        .entry(reference.clone())
                        .or_default()
                        .insert(path.to_owned());
                }
            }
            self.sections_by_document
                .insert(path.to_owned(), parsed_sections);
        }
        self.resolve_document(path);
    }

    fn resolve_document(&mut self, path: &str) {
        self.resolved_document_count = self.resolved_document_count.saturating_add(1);
        let Some(sections) = self.sections_by_document.get(path) else {
            self.anchors_by_document.remove(path);
            return;
        };
        let mut resolved = Vec::new();
        for section in sections {
            let linked_nodes = section
                .extracted_references
                .iter()
                .filter(|reference| self.known_nodes.contains(reference.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            if !linked_nodes.is_empty() {
                resolved.push(DocumentShotAnchor {
                    doc_path: path.to_owned(),
                    heading: section.heading.clone(),
                    byte_range: section.byte_range.clone(),
                    linked_nodes,
                });
            }
        }
        if resolved.is_empty() {
            self.anchors_by_document.remove(path);
        } else {
            self.anchors_by_document.insert(path.to_owned(), resolved);
        }
    }
}

fn parse_document_sections(content: &str) -> Vec<ParsedDocumentSection> {
    let sections = split_markdown_sections(content);
    let mut parsed = Vec::new();
    for (heading, byte_range) in sections {
        let Some(slice) = content.get(byte_range.clone()) else {
            continue;
        };
        let extracted_references = extract_all_refs(slice);
        if !extracted_references.is_empty() {
            parsed.push(ParsedDocumentSection {
                heading,
                byte_range,
                extracted_references,
            });
        }
    }
    parsed
}

fn extract_all_refs(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index + 2 < bytes.len() {
        if bytes.get(index) == Some(&b'@') && bytes.get(index + 1) == Some(&b'{') {
            if index > 0 && bytes.get(index - 1) == Some(&b'\\') {
                index += 2;
                continue;
            }
            let start = index + 2;
            if let Some(remaining) = text.get(start..)
                && let Some(relative_end) = remaining.find('}')
            {
                let Some(raw) = remaining.get(..relative_end) else {
                    index += 2;
                    continue;
                };
                if raw.contains('{') || raw.contains('\n') {
                    index += 2;
                    continue;
                }
                let root = raw.split(['/', '#']).next().unwrap_or("").trim();
                if seen.insert(root.to_string()) {
                    found.push(root.to_string());
                }
                index = start + relative_end + 1;
                continue;
            }
        }
        index += 1;
    }
    found
}

fn extract_matching_refs(text: &str, known_nodes: &BTreeSet<String>) -> Vec<String> {
    extract_all_refs(text)
        .into_iter()
        .filter(|root| known_nodes.contains(root.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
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
    fn script_canvas_link_index_maps_bidirectionally() {
        let mut docs = BTreeMap::new();
        docs.insert(
            "docs/ep01.md".into(),
            "# Shot 1\nUse @{shot_01} for establishing.\n\n# Shot 2\nCut to @{shot_02#first}.\n"
                .into(),
        );
        let nodes = BTreeSet::from(["shot_01".into(), "shot_02".into()]);
        let index = ScriptCanvasLinkIndex::build(&docs, &nodes);

        assert_eq!(index.nodes_for_cursor("docs/ep01.md", 12), vec!["shot_01"]);
        let shot_two_offset = docs["docs/ep01.md"].find("# Shot 2").expect("heading");
        assert_eq!(
            index.nodes_for_cursor("docs/ep01.md", shot_two_offset),
            vec!["shot_02"]
        );
        let anchors = index.anchors_for_node("shot_02");
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].heading, "Shot 2");
    }

    #[test]
    fn script_canvas_link_index_skips_escaped_refs_fenced_headings_and_non_atx_hashes() {
        let mut docs = BTreeMap::new();
        docs.insert(
            "docs/ep02.md".into(),
            "# Real Heading
```md
# Fake Fenced Heading
```
~~~text
## Fake Tilde Heading
~~~
#hashtag
####### Seven
Escaped \\@{shot_01} and real @{shot_02}.
"
            .into(),
        );
        let nodes = BTreeSet::from(["shot_01".into(), "shot_02".into()]);
        let index = ScriptCanvasLinkIndex::build(&docs, &nodes);

        assert!(index.anchors_for_node("shot_01").is_empty());
        let anchors = index.anchors_for_node("shot_02");
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].heading, "Real Heading");
    }

    fn assert_incremental_matches_full(
        incremental: &IncrementalScriptCanvasIndex,
        documents: &BTreeMap<String, String>,
        known_nodes: &BTreeSet<String>,
    ) {
        let full = ScriptCanvasLinkIndex::build(documents, known_nodes);
        assert_eq!(incremental.to_link_index(), full);
        for (document_path, content) in documents {
            for offset in 0..=content.len() {
                assert_eq!(
                    incremental.nodes_for_cursor(document_path, offset),
                    full.nodes_for_cursor(document_path, offset),
                    "cursor mismatch at {document_path}:{offset}"
                );
            }
        }
        for node_id in known_nodes {
            assert_eq!(
                incremental.anchors_for_node(node_id),
                full.anchors_for_node(node_id),
                "node anchors mismatch for {node_id}"
            );
        }
    }

    #[test]
    fn incremental_script_canvas_index_matches_full_build_across_edits_and_node_changes() {
        let mut documents = BTreeMap::new();
        documents.insert(
            "docs/ep01.md".to_owned(),
            "# Intro
Unresolved @{shot_future}.
# Shot 1
Use @{shot_01}.
# Shot 2
Use @{shot_02#first}.
"
                .to_owned(),
        );
        documents.insert(
            "docs/ep02.md".to_owned(),
            "# Scene A
Only @{shot_03}.
# Empty
No refs here.
# Scene B
Link @{shot_01} and @{shot_02}.
"
                .to_owned(),
        );
        let mut known_nodes = BTreeSet::from(["shot_01".to_owned(), "shot_02".to_owned()]);

        let mut incremental = IncrementalScriptCanvasIndex::from_documents(&documents, &known_nodes);
        assert_eq!(incremental.parsed_document_count(), 2);
        assert_eq!(incremental.resolved_document_count(), 2);
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);

        assert!(
            incremental
                .document_paths_for_reference("shot_future")
                .is_some_and(|paths| paths.contains("docs/ep01.md"))
        );

        let updated_ep01 = "# Intro
Now @{shot_future} and @{shot_01}.
# Shot 2
Use @{shot_02}.
".to_owned();
        documents.insert("docs/ep01.md".to_owned(), updated_ep01.clone());
        incremental.update_document("docs/ep01.md", &updated_ep01, &known_nodes);
        assert_eq!(incremental.parsed_document_count(), 3);
        assert_eq!(incremental.resolved_document_count(), 3);
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);

        known_nodes.insert("shot_future".to_owned());
        incremental.update_known_nodes(&known_nodes);
        assert_eq!(incremental.parsed_document_count(), 3);
        assert_eq!(incremental.resolved_document_count(), 4);
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);

        known_nodes.remove("shot_02");
        known_nodes.insert("shot_02_renamed".to_owned());
        incremental.update_known_nodes(&known_nodes);
        assert_eq!(incremental.parsed_document_count(), 3);
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);

        known_nodes.insert("shot_03".to_owned());
        incremental.update_known_nodes(&known_nodes);
        assert_eq!(incremental.parsed_document_count(), 3);
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);

        documents.remove("docs/ep02.md");
        incremental.remove_document("docs/ep02.md");
        assert!(incremental.document_paths_for_reference("shot_03").is_none());
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);
    }

    #[test]
    fn incremental_script_canvas_index_preserves_shared_boundary_later_match_wins() {
        let content = "# First
@{shot_a}
# Second
@{shot_b}
# Gap
no link
# Third
@{shot_c}
";
        let mut documents = BTreeMap::new();
        documents.insert("docs/script.md".to_owned(), content.to_owned());
        let known_nodes = BTreeSet::from([
            "shot_a".to_owned(),
            "shot_b".to_owned(),
            "shot_c".to_owned(),
        ]);

        let incremental = IncrementalScriptCanvasIndex::from_documents(&documents, &known_nodes);
        let full = ScriptCanvasLinkIndex::build(&documents, &known_nodes);

        let second_boundary = content.find("# Second").expect("second heading");
        assert_eq!(
            incremental.nodes_for_cursor("docs/script.md", second_boundary),
            vec!["shot_b"]
        );
        assert_eq!(
            incremental.cursor_anchor("docs/script.md", second_boundary).map(|anchor| anchor.heading.as_str()),
            Some("Second")
        );

        let gap_boundary = content.find("# Gap").expect("gap heading");
        assert_eq!(
            incremental.nodes_for_cursor("docs/script.md", gap_boundary),
            full.nodes_for_cursor("docs/script.md", gap_boundary)
        );
        assert_eq!(
            incremental.nodes_for_cursor("docs/script.md", gap_boundary + 4),
            Vec::<&str>::new()
        );
        assert_incremental_matches_full(&incremental, &documents, &known_nodes);
    }
}
