use std::collections::{BTreeMap, BTreeSet};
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
                relative_path: format!("nodes/{node_id}.xml"),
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

fn extract_matching_refs(text: &str, known_nodes: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i + 2 < bytes.len() {
        if bytes[i] == b'@' && bytes[i + 1] == b'{' {
            if i > 0 && bytes.get(i - 1) == Some(&b'\\') {
                i += 2;
                continue;
            }
            let start = i + 2;
            if let Some(rel_end) = text[start..].find('}') {
                let raw = &text[start..start + rel_end];
                if raw.contains('{') || raw.contains('\n') {
                    i += 2;
                    continue;
                }
                let root = raw.split(['/', '#']).next().unwrap_or("").trim();
                if known_nodes.contains(root) && seen.insert(root.to_string()) {
                    found.push(root.to_string());
                }
                i = start + rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
    found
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
}
