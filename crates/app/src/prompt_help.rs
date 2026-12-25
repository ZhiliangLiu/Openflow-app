use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::time::{Duration, SystemTime};

use agent::{
    AgentCommand, AgentError, AgentMention, AttachmentStore, CommandOutcome, FrozenProjectContext,
    ImageInput, ImageReference, MentionMedia, MentionSource, MessagePart, PromptDecision,
    PromptDecisionView, SessionFile, SessionHandle, SessionMessageRole, SessionSnapshot,
    ToolStatus, UserMessage, WorkspaceId,
};
use project_model::{
    CompilePlan, CompileResult, CreativeLintFinding, Diagnostic, DiagnosticCode, EntityKind,
    GenerationKind, GenerationParams, InputRole, MAX_PROMPT_CHARACTERS, MediaType, ModelTask,
    NodeKey, PromptLintOptions, PromptPart, ResolvedMedia, STYLE_DEFAULT_MAX_CHARS, SelectorValue,
    SlotSource, StoryboardRow, SymbolCategory, SymbolId, SymbolRow, Target, escape_xml_attribute,
    escape_xml_text, lint_prompt_with_scripts, parse_generation_node, parse_target, resolve,
    resolve_in_scope, scan_references, selector_text, storyboard_clip_rows,
};
use providers::{ModelParameterSchema, PromptSlotSyntax};
use serde_json::Value;
use types::CancellationToken;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions};

use crate::adapters::attachment_store::WorkspaceAttachmentStore;
use crate::adapters::creative_lint_tool::project_scripts;
use crate::adapters::run_admission::AgentManager;
use crate::agent_queries::{
    CHEAT_SHEET, agent_cards, annotate_media_cards, diagnostic_message, project_overview_value,
};
use crate::builtin_assets::{format_rule_for_prompt_help, video_format_reference_for_model};
use crate::local_compositor::TITLE_CARD_MODEL_ID;
use crate::platform_entry::{
    extract_reference_video_frame, probe_reference_video_facts, select_reference_video_frame,
};
use crate::semantic_canvas::{film_ordered_shots, result_path_for_key};
use crate::semantic_recipe::{
    SemanticGenerationRecipeEdit, update_semantic_generation_recipe_in_runtime,
    validate_generation_prompt_edit,
};
use crate::{
    AppError, AppHandle, PromptHelpIntent, PromptHelpTurn, PromptProposal,
    PromptProposalDiagnostic, PromptProposalStatus, SemanticModelParameterType,
    SemanticModelSchema, SemanticSnapshot, app_error,
};

pub(crate) const PROMPT_HELP_CONTEXT_BYTE_LIMIT: usize = 65_536;
pub(crate) const PROMPT_HELP_IMAGE_LIMIT: usize = 20;
const PROMPT_HELP_OMISSION_RESERVE: usize = 512;
const NEWER_CLIP_TOLERANCE: Duration = Duration::from_secs(5);
const MINIMAX_H3_FORMAT: &str = "references/methods/formatRules/minimaxH3.md";
const GEMINI_OMNI_FORMAT: &str = "references/methods/formatRules/geminiOmni.md";
const CONTROL_STRINGS: [&str; 3] = ["<first_frame>", "<last_frame>", "<image_ref_{n}>"];
const FIRST_FRAME_SENTENCE: &str = "For the target video, at 0.00 seconds into the target video, <Picture 1> (from [Shot 1]) is fully referenced.";
const BOTH_FRAMES_SENTENCE: &str = "How the reference pictures align with the target video — Picture 1 (from Shot 1) aligns with the 0.00-second mark of the target video; Picture 2 (from Shot N) aligns with the S.SS-second mark of the target video.";
const LAST_FRAME_SENTENCE: &str = "How the reference pictures align with the target video — <Picture 1> (from [Shot N]) aligns with the S.SS-second mark of the target video.";
const FRAME_SENTENCE_OPENINGS: [&str; 2] = [
    "For the target video, at 0.00 seconds into the target video",
    "How the reference pictures align with the target video",
];
const REFERENCE_KEYS: [&str; 6] = [
    "subject_definitions",
    "summary",
    "retention_analysis",
    "detailed_description",
    "overall_soundscape",
    "non_diegetic_music",
];
const PLAIN_KEYS: [&str; 3] = [
    "integrated_multimodal_description",
    "overall_soundscape",
    "non_diegetic_music",
];
const ORDINALS: [&str; 9] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
];
const QUOTATION_MARKS: [(&str, &str); 5] = [
    ("<d>", "</d>"),
    ("\"", "\""),
    ("“", "”"),
    ("「", "」"),
    ("『", "』"),
];
const FRAME_SENTENCE_PLACEHOLDERS: [&str; 2] = ["Shot N", "S.SS"];
const SHORT_VISUAL_TASK_LENGTH: usize = 4;

pub(crate) fn prompt_help_row<'a>(
    snapshot: &'a project_model::SemanticSnapshot,
    node: &SymbolId,
) -> Option<&'a project_model::SymbolRow> {
    snapshot.symbols().find(|row| {
        row.members().is_empty()
            && row.root() == node
            && row.category() == SymbolCategory::GenerationNode
    })
}

fn prompt_help_node_key(
    snapshot: &project_model::SemanticSnapshot,
    node: &SymbolId,
) -> Option<project_model::NodeKey> {
    let row = prompt_help_row(snapshot, node)?;
    Some(project_model::NodeKey::new(
        row.scope().clone(),
        node.clone(),
    ))
}

#[derive(Clone, Debug)]
pub(crate) struct PromptHelpRunContext {
    pub(crate) node: SymbolId,
    pub(crate) base_prompt: String,
}

#[derive(Clone, Debug)]
pub(crate) struct PromptValidation {
    pub(crate) blocking: Vec<PromptProposalDiagnostic>,
    pub(crate) warnings: Vec<PromptProposalDiagnostic>,
}

impl PromptValidation {
    fn push(&mut self, diagnostic: PromptProposalDiagnostic) {
        let diagnostics = if diagnostic.severity() == "error" {
            &mut self.blocking
        } else {
            &mut self.warnings
        };
        push_unique_diagnostic(diagnostics, diagnostic);
    }
}

#[derive(Clone, Debug, Default)]
struct CompilePreviewSection {
    status: String,
    pending_count: usize,
    diagnostics: Vec<String>,
    compiled_text: String,
    slots: Vec<String>,
    unavailable_code: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct ReferenceSection {
    address: String,
    entity_name: String,
    variant_name: String,
    bare: bool,
    binds_primary_image_slot: bool,
    aliases: Vec<String>,
    description: Option<String>,
    primary_media: Option<String>,
    referenced_image_id: Option<String>,
    default_address: Option<String>,
    default_variant_name: Option<String>,
    default_description: Option<String>,
    default_media: Option<String>,
    default_image_id: Option<String>,
}

#[derive(Clone, Debug)]
struct TemplateSection {
    mention_index: usize,
    id: String,
    kind: String,
    scope: String,
    body: String,
}

#[derive(Clone, Debug)]
struct StyleSection {
    address: String,
    name: String,
    aliases: Vec<String>,
    description: Option<String>,
    media: Option<String>,
    image_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShotLink {
    Frame,
    Sequence,
    CanvasOrder,
}

impl ShotLink {
    fn as_str(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Sequence => "sequence",
            Self::CanvasOrder => "canvas_order",
        }
    }
}

#[derive(Clone, Debug)]
struct NeighborShotSection {
    tag: &'static str,
    id: String,
    name: String,
    model: String,
    link: ShotLink,
    clip_ready: bool,
    clip_newer_than_prompt: bool,
    frame_name: &'static str,
    frame: Option<StructuredInputMedia>,
    image_id: Option<String>,
    prompt: String,
}

#[derive(Clone, Copy, Debug)]
struct FormatRulesSection {
    reference: &'static str,
    body: &'static str,
}

#[derive(Clone, Debug)]
struct StoryboardSection {
    document: String,
    rows: Vec<StoryboardRow>,
}

#[derive(Clone, Debug)]
struct BuiltTemplateBody {
    mention_index: usize,
    body: String,
    truncated: bool,
    omitted: bool,
}

#[derive(Clone, Debug)]
struct BuiltPack {
    text: String,
    templates: Vec<BuiltTemplateBody>,
}

#[derive(Clone, Debug, Default)]
struct PromptHelpPackInput {
    project_language: String,
    node_section: String,
    current_prompt: String,
    compile_preview: CompilePreviewSection,
    turn_intent: String,
    turn_text: String,
    turn_references: Vec<String>,
    turn_templates: Vec<String>,
    skill_name: String,
    skill_body: String,
    format_rules: Option<FormatRulesSection>,
    decisions: Vec<String>,
    decision_excerpts: Vec<String>,
    references: Vec<ReferenceSection>,
    storyboard: Option<StoryboardSection>,
    neighbor_shots: Vec<NeighborShotSection>,
    templates: Vec<TemplateSection>,
    aspect_ratio: String,
    resolution: String,
    fps: u32,
    language: String,
    style_entities: Vec<StyleSection>,
    schema_details: Vec<String>,
    mentions: Vec<String>,
    image_omissions: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct OptionalOutputs {
    compile_preview: String,
    references: String,
    storyboard: String,
    neighbor_shots: String,
    reference_defaults: String,
    templates: String,
    style_descriptions: String,
    schema_details: String,
    mentions: String,
    decision_excerpts: String,
}

impl OptionalOutputs {
    fn cost(&self, templates: &[TemplateSection]) -> usize {
        self.compile_preview.len()
            + self.references.len()
            + self.storyboard.len()
            + self.neighbor_shots.len()
            + self.reference_defaults.len()
            + self.templates.len()
            + self.style_descriptions.len()
            + self.schema_details.len()
            + self.mentions.len()
            + self.decision_excerpts.len()
            + templates
                .iter()
                .map(|template| template.body.len())
                .sum::<usize>()
    }
}

fn escape_text(value: &str) -> String {
    escape_xml_text(value)
}

fn escape_attr(value: &str) -> String {
    escape_xml_attribute(value)
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn render_wrapped_items(open: &str, close: &str, items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut output = String::new();
    output.push_str(open);
    output.push('\n');
    for item in items {
        output.push_str(item);
        output.push('\n');
    }
    output.push_str(close);
    output.push('\n');
    output
}

fn assemble_pack(
    input: &PromptHelpPackInput,
    outputs: &OptionalOutputs,
    notes: &[String],
) -> String {
    let mut output = String::from("<prompt_help_context>\n");
    output.push_str(&format!(
        "<project_language>{}</project_language>\n",
        escape_text(&input.project_language)
    ));
    output.push_str(&input.node_section);
    if !input.node_section.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(&format!(
        "<current_prompt>{}</current_prompt>\n",
        escape_text(&input.current_prompt)
    ));
    output.push_str(&format!(
        "<compile_preview status=\"{}\" pending=\"{}\"",
        escape_attr(&input.compile_preview.status),
        input.compile_preview.pending_count
    ));
    if let Some(code) = &input.compile_preview.unavailable_code {
        output.push_str(&format!(" unavailable_code=\"{}\"", escape_attr(code)));
    }
    output.push_str(">\n");
    for line in &input.compile_preview.diagnostics {
        output.push_str(line);
        output.push('\n');
    }
    output.push_str(&outputs.compile_preview);
    output.push_str("</compile_preview>\n");
    output.push_str(&format!(
        "<turn intent=\"{}\">\n",
        escape_attr(&input.turn_intent)
    ));
    output.push_str(&format!("<text>{}</text>\n", escape_text(&input.turn_text)));
    output.push_str(&format!(
        "<referenced_addresses>{}</referenced_addresses>\n",
        escape_text(&input.turn_references.join(", "))
    ));
    output.push_str(&format!(
        "<template_ids>{}</template_ids>\n",
        escape_text(&input.turn_templates.join(", "))
    ));
    output.push_str("</turn>\n");
    output.push_str(&format!(
        "<skill name=\"{}\" scope=\"builtin\">\n{}\n</skill>\n",
        escape_attr(&input.skill_name),
        escape_text(&input.skill_body)
    ));
    if let Some(rules) = &input.format_rules {
        output.push_str(&format!(
            "<format_rules reference=\"{}\" scope=\"builtin\">\n{}\n</format_rules>\n",
            escape_attr(rules.reference),
            escape_text(rules.body)
        ));
    }
    output.push_str("<proposal_decisions>\n");
    for line in &input.decisions {
        output.push_str(line);
        output.push('\n');
    }
    output.push_str("<note>Full prior turns are in conversation history.</note>\n");
    output.push_str("</proposal_decisions>\n");
    output.push_str(&outputs.storyboard);
    output.push_str(&outputs.neighbor_shots);
    output.push_str(&outputs.references);
    output.push_str(&outputs.reference_defaults);
    output.push_str(&outputs.templates);
    output.push_str("<project>\n");
    output.push_str(&format!(
        "<creative_defaults aspect_ratio=\"{}\" resolution=\"{}\" fps=\"{}\" language=\"{}\"/>\n",
        escape_attr(&input.aspect_ratio),
        escape_attr(&input.resolution),
        input.fps,
        escape_attr(&input.language)
    ));
    output.push_str("<style_entities>\n");
    for style in &input.style_entities {
        output.push_str(&format!(
            "<style_entity address=\"{}\" name=\"{}\"/>\n",
            escape_attr(&style.address),
            escape_attr(&style.name)
        ));
    }
    output.push_str("</style_entities>\n");
    output.push_str(&outputs.style_descriptions);
    output.push_str("</project>\n");
    output.push_str(&outputs.schema_details);
    output.push_str(&outputs.mentions);
    output.push_str(&outputs.decision_excerpts);
    for line in &input.image_omissions {
        output.push_str(line);
        output.push('\n');
    }
    if !notes.is_empty() {
        output.push_str("<omitted_sections>\n");
        for note in notes {
            output.push_str(note);
            output.push('\n');
        }
        output.push_str("</omitted_sections>\n");
    }
    output.push_str("</prompt_help_context>\n");
    output
}

fn render_compile_preview_text(preview: &CompilePreviewSection) -> String {
    if preview.compiled_text.is_empty() && preview.slots.is_empty() {
        return String::new();
    }
    let mut output = String::from("<compile_preview_text>\n");
    if !preview.compiled_text.is_empty() {
        output.push_str(&format!(
            "<compiled_prompt>{}</compiled_prompt>\n",
            escape_text(&preview.compiled_text)
        ));
    }
    if !preview.slots.is_empty() {
        output.push_str("<slots>\n");
        for slot in &preview.slots {
            output.push_str("  ");
            output.push_str(slot);
            output.push('\n');
        }
        output.push_str("</slots>\n");
    }
    output.push_str("</compile_preview_text>\n");
    output
}

fn allocate_compile_preview(
    preview: &CompilePreviewSection,
    budget: &mut usize,
    notes: &mut Vec<String>,
) -> String {
    let full = render_compile_preview_text(preview);
    if full.is_empty() {
        return String::new();
    }
    if full.len() <= *budget {
        *budget -= full.len();
        return full;
    }
    let open = "<compile_preview_text>\n";
    let close = "</compile_preview_text>\n";
    let marker = "[truncated]";
    if *budget <= open.len() + close.len() + marker.len() + 8 {
        notes.push("<omitted section=\"compile_preview_text\" reason=\"budget\"/>".to_owned());
        return String::new();
    }
    let available = *budget - open.len() - close.len();
    let compiled_open = "<compiled_prompt>";
    let compiled_close = "</compiled_prompt>\n";
    let slots_open = "<slots>\n";
    let slots_close = "</slots>\n";
    let compiled_escaped = escape_text(&preview.compiled_text);
    let slots_full = if preview.slots.is_empty() {
        String::new()
    } else {
        let mut block = String::from(slots_open);
        for slot in &preview.slots {
            block.push_str("  ");
            block.push_str(slot);
            block.push('\n');
        }
        block.push_str(slots_close);
        block
    };
    let mut compiled_block = String::new();
    let mut slots_block = String::new();
    let mut truncated = false;
    let compiled_wrapper = compiled_open.len() + compiled_close.len();
    if !slots_full.is_empty() && slots_full.len() <= available {
        slots_block = slots_full;
        if !preview.compiled_text.is_empty() {
            let room = available - slots_block.len();
            if room > compiled_wrapper + marker.len() + 8 {
                let text_room = room - compiled_wrapper;
                if compiled_escaped.len() <= text_room {
                    compiled_block = format!("{compiled_open}{compiled_escaped}{compiled_close}");
                } else {
                    let keep = text_room.saturating_sub(marker.len());
                    compiled_block = format!(
                        "{compiled_open}{}{marker}{compiled_close}",
                        truncate_utf8(&compiled_escaped, keep)
                    );
                    truncated = true;
                }
            } else {
                notes.push(
                    "<omitted section=\"compile_preview_text\" field=\"compiled_prompt\" reason=\"budget\"/>"
                        .to_owned(),
                );
            }
        }
    } else if !preview.slots.is_empty() {
        if !preview.compiled_text.is_empty() {
            notes.push(
                "<omitted section=\"compile_preview_text\" field=\"compiled_prompt\" reason=\"budget\"/>"
                    .to_owned(),
            );
        }
        let wrapper = slots_open.len() + slots_close.len();
        if available > wrapper + marker.len() + 8 {
            let mut remaining = available - wrapper;
            let mut block = String::from(slots_open);
            let mut omitted = false;
            let mut used_slot = false;
            for (index, slot) in preview.slots.iter().enumerate() {
                if omitted {
                    notes.push(format!("<omitted slot=\"{index}\" reason=\"budget\"/>"));
                    continue;
                }
                let line = format!("  {slot}\n");
                if line.len() <= remaining {
                    block.push_str(&line);
                    remaining -= line.len();
                    used_slot = true;
                    continue;
                }
                if remaining > marker.len() + 16 {
                    let keep = remaining.saturating_sub(marker.len() + 1);
                    let truncated_line = truncate_utf8(&line, keep);
                    block.push_str(truncated_line);
                    block.push_str(marker);
                    block.push('\n');
                    notes.push(format!(
                        "<truncated section=\"compile_preview_text\" slot=\"{index}\"/>"
                    ));
                    truncated = true;
                    used_slot = true;
                    omitted = true;
                    continue;
                }
                notes.push(format!("<omitted slot=\"{index}\" reason=\"budget\"/>"));
                omitted = true;
            }
            block.push_str(slots_close);
            if used_slot && block.len() <= available {
                slots_block = block;
            }
        }
    } else if !preview.compiled_text.is_empty() {
        if available > compiled_wrapper + marker.len() + 8 {
            let text_room = available - compiled_wrapper;
            if compiled_escaped.len() <= text_room {
                compiled_block = format!("{compiled_open}{compiled_escaped}{compiled_close}");
            } else {
                let keep = text_room.saturating_sub(marker.len());
                compiled_block = format!(
                    "{compiled_open}{}{marker}{compiled_close}",
                    truncate_utf8(&compiled_escaped, keep)
                );
                truncated = true;
            }
        }
    }
    if compiled_block.is_empty() && slots_block.is_empty() {
        notes.push("<omitted section=\"compile_preview_text\" reason=\"budget\"/>".to_owned());
        return String::new();
    }
    let output = format!("{open}{compiled_block}{slots_block}{close}");
    if output.len() > *budget {
        notes.push("<omitted section=\"compile_preview_text\" reason=\"budget\"/>".to_owned());
        return String::new();
    }
    *budget -= output.len();
    if truncated {
        notes.push("<truncated section=\"compile_preview_text\"/>".to_owned());
    }
    output
}

fn render_reference_primary_item(reference: &ReferenceSection) -> String {
    let mut item = format!(
        "<reference address=\"{}\" name=\"{}\" entity=\"{}\" variant=\"{}\" bare=\"{}\" binds_primary_image_slot=\"{}\">",
        escape_attr(&reference.address),
        escape_attr(&reference.variant_name),
        escape_attr(&reference.entity_name),
        escape_attr(&reference.variant_name),
        reference.bare,
        reference.binds_primary_image_slot
    );
    if !reference.aliases.is_empty() {
        item.push_str(&format!(
            "<aliases>{}</aliases>",
            escape_text(&reference.aliases.join(", "))
        ));
    }
    if let Some(description) = &reference.description {
        item.push_str(&format!(
            "<description>{}</description>",
            escape_text(description)
        ));
    }
    if let Some(media) = &reference.primary_media {
        item.push_str(&format!("<primary_media path=\"{}\"", escape_attr(media)));
        if let Some(image_id) = &reference.referenced_image_id {
            item.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id)));
        }
        item.push_str("/>");
    }
    item.push_str("</reference>");
    item
}

fn render_reference_default_item(reference: &ReferenceSection) -> Option<String> {
    let address = reference.default_address.as_ref()?;
    let has_default_description = reference.default_description.is_some();
    let has_default_media = reference.default_media.is_some();
    if !has_default_description && !has_default_media {
        return None;
    }
    let variant = reference
        .default_variant_name
        .as_deref()
        .unwrap_or("default");
    let mut item = format!(
        "<default_variant address=\"{}\" variant=\"{}\">",
        escape_attr(address),
        escape_attr(variant)
    );
    if let Some(description) = &reference.default_description {
        item.push_str(&format!(
            "<default_variant_description>{}</default_variant_description>",
            escape_text(description)
        ));
    }
    if let Some(media) = &reference.default_media {
        item.push_str(&format!(
            "<default_primary_media path=\"{}\"",
            escape_attr(media)
        ));
        if let Some(image_id) = &reference.default_image_id {
            item.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id)));
        }
        item.push_str("/>");
    }
    item.push_str("</default_variant>");
    Some(item)
}

fn render_neighbor_shot_item(shot: &NeighborShotSection) -> String {
    let mut item = format!(
        "<{} id=\"{}\" name=\"{}\" model=\"{}\" link=\"{}\" clip=\"{}\"",
        shot.tag,
        escape_attr(&shot.id),
        escape_attr(&shot.name),
        escape_attr(&shot.model),
        shot.link.as_str(),
        if shot.clip_ready { "ready" } else { "missing" }
    );
    if shot.clip_newer_than_prompt {
        item.push_str(" clip_newer_than_current_prompt=\"true\"");
    }
    if shot.frame.is_some() {
        item.push_str(&format!(" frame=\"{}\"", shot.frame_name));
        match &shot.image_id {
            Some(image_id) => item.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id))),
            None => item.push_str(" lookup=\"view_reference\""),
        }
    }
    item.push_str(&format!(
        "><prompt>{}</prompt></{}>",
        escape_text(&shot.prompt),
        shot.tag
    ));
    item
}

fn storyboard_open_tag(document: &str) -> String {
    format!("<storyboard_rows doc=\"{}\">", escape_attr(document))
}

fn render_storyboard_item(row: &StoryboardRow) -> String {
    let mut item = String::from("<storyboard_row");
    for (name, value) in [
        ("shot", &row.shot_id),
        ("input_mode", &row.input_mode),
        ("duration", &row.duration),
        ("join", &row.join),
        ("visual_task", &row.visual_task),
    ] {
        if !value.is_empty() {
            item.push_str(&format!(" {name}=\"{}\"", escape_attr(value)));
        }
    }
    item.push('>');
    for (name, value) in [
        ("camera", &row.camera),
        ("opening_state", &row.opening_state),
        ("action", &row.action),
        ("ending_state", &row.ending_state),
        ("dialogue_sound", &row.audio_dialogue),
        ("assets", &row.assets),
    ] {
        if !value.is_empty() {
            item.push_str(&format!("<{name}>{}</{name}>", escape_text(value)));
        }
    }
    item.push_str("</storyboard_row>");
    item
}

fn render_style_item(style: &StyleSection) -> String {
    let has_style_image = style.media.as_deref().and_then(image_mime_type).is_some();
    let long_default = style
        .description
        .as_deref()
        .is_some_and(|description| description.chars().count() > STYLE_DEFAULT_MAX_CHARS);
    let mut item = format!(
        "<style_description address=\"{}\" name=\"{}\" has_style_image=\"{has_style_image}\"",
        escape_attr(&style.address),
        escape_attr(&style.name)
    );
    if long_default {
        item.push_str(" long_default=\"true\"");
    }
    item.push('>');
    if !style.aliases.is_empty() {
        item.push_str(&format!(
            "<aliases>{}</aliases>",
            escape_text(&style.aliases.join(", "))
        ));
    }
    if let Some(description) = &style.description {
        let mut preview = description
            .chars()
            .take(STYLE_DEFAULT_MAX_CHARS)
            .collect::<String>();
        if long_default {
            preview.push_str("...");
        }
        item.push_str(&format!(
            "<description>{}</description>",
            escape_text(&preview)
        ));
    }
    if let Some(media) = &style.media {
        item.push_str(&format!("<primary_media path=\"{}\"", escape_attr(media)));
        if let Some(image_id) = &style.image_id {
            item.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id)));
        }
        item.push_str("/>");
    }
    item.push_str("</style_description>");
    item
}

fn render_template_line(
    template: &TemplateSection,
    bytes: usize,
    truncated: bool,
    omitted: bool,
) -> String {
    let mut line = format!(
        "<template id=\"{}\" kind=\"{}\" scope=\"{}\" bytes=\"{}\"",
        escape_attr(&template.id),
        escape_attr(&template.kind),
        escape_attr(&template.scope),
        bytes
    );
    if truncated {
        line.push_str(" truncated=\"true\"");
    }
    if omitted {
        line.push_str(" omitted=\"true\"");
    }
    line.push_str("/>");
    line
}

fn allocate_wrapped_items(
    section: &str,
    open: &str,
    close: &str,
    items: Vec<(String, String)>,
    budget: &mut usize,
    notes: &mut Vec<String>,
) -> String {
    if items.is_empty() {
        return String::new();
    }
    let full_items = items
        .iter()
        .map(|(item, _)| item.clone())
        .collect::<Vec<_>>();
    let full = render_wrapped_items(open, close, &full_items);
    if full.len() <= *budget {
        *budget -= full.len();
        return full;
    }
    let overhead = open.len() + 1 + close.len() + 1;
    if *budget <= overhead + 8 {
        notes.push(format!(
            "<omitted section=\"{section}\" reason=\"budget\"/>"
        ));
        for (_, note) in items {
            notes.push(note);
        }
        return String::new();
    }
    let mut remaining = *budget - overhead;
    let mut output = String::new();
    output.push_str(open);
    output.push('\n');
    let mut used_any = false;
    let mut omitted = false;
    let mut truncated_any = false;
    for (index, (item, note)) in items.into_iter().enumerate() {
        if omitted {
            notes.push(note);
            continue;
        }
        let cost = item.len() + 1;
        if cost <= remaining {
            output.push_str(&item);
            output.push('\n');
            remaining -= cost;
            used_any = true;
            continue;
        }
        let marker = "[truncated]";
        if remaining > marker.len() + 16 {
            let keep = remaining.saturating_sub(marker.len() + 1);
            let truncated = truncate_utf8(&item, keep);
            output.push_str(truncated);
            output.push_str(marker);
            output.push('\n');
            notes.push(format!(
                "<truncated section=\"{section}\" index=\"{index}\"/>"
            ));
            used_any = true;
            omitted = true;
            truncated_any = true;
            remaining = 0;
            continue;
        }
        notes.push(note);
        omitted = true;
    }
    if !used_any {
        notes.push(format!(
            "<omitted section=\"{section}\" reason=\"budget\"/>"
        ));
        return String::new();
    }
    output.push_str(close);
    output.push('\n');
    *budget = if truncated_any { 0 } else { remaining };
    output
}

fn allocate_templates(
    templates: &[TemplateSection],
    budget: &mut usize,
    notes: &mut Vec<String>,
) -> (String, Vec<BuiltTemplateBody>) {
    if templates.is_empty() {
        return (String::new(), Vec::new());
    }
    let total_bytes = templates
        .iter()
        .map(|template| template.body.len())
        .sum::<usize>();
    let full_lines = templates
        .iter()
        .map(|template| render_template_line(template, template.body.len(), false, false))
        .collect::<Vec<_>>();
    let open_full = format!("<templates total_bytes=\"{total_bytes}\">");
    let full = render_wrapped_items(&open_full, "</templates>", &full_lines);
    let full_cost = full.len() + total_bytes;
    if full_cost <= *budget {
        *budget -= full_cost;
        let decisions = templates
            .iter()
            .map(|template| BuiltTemplateBody {
                mention_index: template.mention_index,
                body: template.body.clone(),
                truncated: false,
                omitted: false,
            })
            .collect();
        return (full, decisions);
    }
    let overhead = open_full.len() + 1 + "</templates>".len() + 1;
    if *budget <= overhead + 16 {
        notes.push("<omitted section=\"templates\" reason=\"budget\"/>".to_owned());
        for template in templates {
            notes.push(format!(
                "<omitted template=\"{}\" reason=\"budget\"/>",
                escape_attr(&template.id)
            ));
        }
        return (
            String::new(),
            templates
                .iter()
                .map(|template| BuiltTemplateBody {
                    mention_index: template.mention_index,
                    body: String::new(),
                    truncated: false,
                    omitted: true,
                })
                .collect(),
        );
    }
    let mut remaining = *budget - overhead;
    let mut lines = Vec::new();
    let mut decisions = Vec::new();
    let mut omitted = false;
    let mut truncated_any = false;
    for template in templates {
        if omitted {
            notes.push(format!(
                "<omitted template=\"{}\" reason=\"budget\"/>",
                escape_attr(&template.id)
            ));
            decisions.push(BuiltTemplateBody {
                mention_index: template.mention_index,
                body: String::new(),
                truncated: false,
                omitted: true,
            });
            continue;
        }
        let full_line = render_template_line(template, template.body.len(), false, false);
        let full_cost = full_line.len() + 1 + template.body.len();
        if full_cost <= remaining {
            remaining -= full_cost;
            lines.push(full_line);
            decisions.push(BuiltTemplateBody {
                mention_index: template.mention_index,
                body: template.body.clone(),
                truncated: false,
                omitted: false,
            });
            continue;
        }
        if remaining > 256 {
            let max_body = remaining.saturating_sub(256);
            let truncated_body = truncate_utf8(&template.body, max_body).to_owned();
            let line = render_template_line(template, truncated_body.len(), true, false);
            if line.len() + 1 <= remaining && !truncated_body.is_empty() {
                remaining = 0;
                lines.push(line);
                decisions.push(BuiltTemplateBody {
                    mention_index: template.mention_index,
                    body: truncated_body,
                    truncated: true,
                    omitted: false,
                });
                omitted = true;
                truncated_any = true;
                continue;
            }
        }
        omitted = true;
        notes.push(format!(
            "<omitted template=\"{}\" reason=\"budget\"/>",
            escape_attr(&template.id)
        ));
        decisions.push(BuiltTemplateBody {
            mention_index: template.mention_index,
            body: String::new(),
            truncated: false,
            omitted: true,
        });
    }
    if lines.is_empty() {
        notes.push("<omitted section=\"templates\" reason=\"budget\"/>".to_owned());
        return (String::new(), decisions);
    }
    let output = render_wrapped_items(&open_full, "</templates>", &lines);
    *budget = if truncated_any { 0 } else { remaining };
    if decisions
        .iter()
        .any(|decision| decision.truncated || decision.omitted)
    {
        notes.push("<truncated section=\"templates\"/>".to_owned());
    }
    (output, decisions)
}

fn build_prompt_help_pack(input: &PromptHelpPackInput) -> BuiltPack {
    let full_templates = input
        .templates
        .iter()
        .map(|template| BuiltTemplateBody {
            mention_index: template.mention_index,
            body: template.body.clone(),
            truncated: false,
            omitted: false,
        })
        .collect::<Vec<_>>();
    let full_outputs = OptionalOutputs {
        compile_preview: render_compile_preview_text(&input.compile_preview),
        references: render_wrapped_items(
            "<references>",
            "</references>",
            &input
                .references
                .iter()
                .map(render_reference_primary_item)
                .collect::<Vec<_>>(),
        ),
        storyboard: input
            .storyboard
            .as_ref()
            .map(|storyboard| {
                render_wrapped_items(
                    &storyboard_open_tag(&storyboard.document),
                    "</storyboard_rows>",
                    &storyboard
                        .rows
                        .iter()
                        .map(render_storyboard_item)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default(),
        neighbor_shots: render_wrapped_items(
            "<neighbor_shots>",
            "</neighbor_shots>",
            &input
                .neighbor_shots
                .iter()
                .map(render_neighbor_shot_item)
                .collect::<Vec<_>>(),
        ),
        reference_defaults: render_wrapped_items(
            "<reference_default_variants>",
            "</reference_default_variants>",
            &input
                .references
                .iter()
                .filter_map(render_reference_default_item)
                .collect::<Vec<_>>(),
        ),
        templates: render_wrapped_items(
            &format!(
                "<templates total_bytes=\"{}\">",
                input
                    .templates
                    .iter()
                    .map(|template| template.body.len())
                    .sum::<usize>()
            ),
            "</templates>",
            &input
                .templates
                .iter()
                .map(|template| render_template_line(template, template.body.len(), false, false))
                .collect::<Vec<_>>(),
        ),
        style_descriptions: render_wrapped_items(
            "<style_descriptions>",
            "</style_descriptions>",
            &input
                .style_entities
                .iter()
                .map(render_style_item)
                .collect::<Vec<_>>(),
        ),
        schema_details: render_wrapped_items(
            "<model_schema_details>",
            "</model_schema_details>",
            &input.schema_details,
        ),
        mentions: render_wrapped_items("<mentions>", "</mentions>", &input.mentions),
        decision_excerpts: render_wrapped_items(
            "<decision_excerpts>",
            "</decision_excerpts>",
            &input.decision_excerpts,
        ),
    };
    let protected_len = assemble_pack(input, &OptionalOutputs::default(), &[]).len();
    let full_cost = full_outputs.cost(&input.templates);
    if protected_len + full_cost <= PROMPT_HELP_CONTEXT_BYTE_LIMIT {
        return BuiltPack {
            text: assemble_pack(input, &full_outputs, &[]),
            templates: full_templates,
        };
    }
    let available_total = PROMPT_HELP_CONTEXT_BYTE_LIMIT.saturating_sub(protected_len);
    let reserve = PROMPT_HELP_OMISSION_RESERVE.min(available_total / 8);
    let mut budget = available_total.saturating_sub(reserve);
    let mut notes = Vec::new();
    let mut outputs = OptionalOutputs::default();

    outputs.compile_preview =
        allocate_compile_preview(&input.compile_preview, &mut budget, &mut notes);
    outputs.references = allocate_wrapped_items(
        "references",
        "<references>",
        "</references>",
        input
            .references
            .iter()
            .map(|reference| {
                (
                    render_reference_primary_item(reference),
                    format!(
                        "<omitted reference=\"{}\" reason=\"budget\"/>",
                        escape_attr(&reference.address)
                    ),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    if let Some(storyboard) = &input.storyboard {
        outputs.storyboard = allocate_wrapped_items(
            "storyboard_rows",
            &storyboard_open_tag(&storyboard.document),
            "</storyboard_rows>",
            storyboard
                .rows
                .iter()
                .map(|row| {
                    (
                        render_storyboard_item(row),
                        format!(
                            "<omitted storyboard_row=\"{}\" reason=\"budget\"/>",
                            escape_attr(&row.shot_id)
                        ),
                    )
                })
                .collect(),
            &mut budget,
            &mut notes,
        );
    }
    outputs.neighbor_shots = allocate_wrapped_items(
        "neighbor_shots",
        "<neighbor_shots>",
        "</neighbor_shots>",
        input
            .neighbor_shots
            .iter()
            .map(|shot| {
                (
                    render_neighbor_shot_item(shot),
                    format!(
                        "<omitted {}=\"{}\" reason=\"budget\"/>",
                        shot.tag,
                        escape_attr(&shot.id)
                    ),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    outputs.reference_defaults = allocate_wrapped_items(
        "reference_default_variants",
        "<reference_default_variants>",
        "</reference_default_variants>",
        input
            .references
            .iter()
            .filter_map(|reference| {
                render_reference_default_item(reference).map(|item| {
                    (
                        item,
                        format!(
                            "<omitted default_variant=\"{}\" reason=\"budget\"/>",
                            escape_attr(
                                reference
                                    .default_address
                                    .as_deref()
                                    .unwrap_or(&reference.address)
                            )
                        ),
                    )
                })
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    let (templates_output, template_decisions) =
        allocate_templates(&input.templates, &mut budget, &mut notes);
    outputs.templates = templates_output;
    outputs.style_descriptions = allocate_wrapped_items(
        "style_descriptions",
        "<style_descriptions>",
        "</style_descriptions>",
        input
            .style_entities
            .iter()
            .map(|style| {
                (
                    render_style_item(style),
                    format!(
                        "<omitted style_entity=\"{}\" reason=\"budget\"/>",
                        escape_attr(&style.address)
                    ),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    outputs.schema_details = allocate_wrapped_items(
        "model_schema_details",
        "<model_schema_details>",
        "</model_schema_details>",
        input
            .schema_details
            .iter()
            .enumerate()
            .map(|(index, item)| {
                (
                    item.clone(),
                    format!("<omitted schema_detail=\"{index}\" reason=\"budget\"/>"),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    outputs.mentions = allocate_wrapped_items(
        "mentions",
        "<mentions>",
        "</mentions>",
        input
            .mentions
            .iter()
            .enumerate()
            .map(|(index, item)| {
                (
                    item.clone(),
                    format!("<omitted mention=\"{index}\" reason=\"budget\"/>"),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    outputs.decision_excerpts = allocate_wrapped_items(
        "decision_excerpts",
        "<decision_excerpts>",
        "</decision_excerpts>",
        input
            .decision_excerpts
            .iter()
            .enumerate()
            .map(|(index, item)| {
                (
                    item.clone(),
                    format!("<omitted decision_excerpt=\"{index}\" reason=\"budget\"/>"),
                )
            })
            .collect(),
        &mut budget,
        &mut notes,
    );
    let mut notes_budget = reserve.min(PROMPT_HELP_OMISSION_RESERVE).saturating_sub(64);
    let mut kept_notes = Vec::new();
    for note in notes {
        let cost = note.len() + 1;
        if cost <= notes_budget {
            notes_budget -= cost;
            kept_notes.push(note);
        }
    }
    BuiltPack {
        text: assemble_pack(input, &outputs, &kept_notes),
        templates: template_decisions,
    }
}

fn parse_proposal_range(value: Option<&Value>) -> Option<Range<usize>> {
    let values = value?.as_array()?;
    if values.len() != 2 {
        return None;
    }
    let start = usize::try_from(values.first()?.as_u64()?).ok()?;
    let end = usize::try_from(values.get(1)?.as_u64()?).ok()?;
    (start <= end).then_some(start..end)
}

fn parse_proposal_diagnostics(value: Option<&Value>) -> Vec<PromptProposalDiagnostic> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let object = item.as_object()?;
            let code = object
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("app.prompt_help_proposal_invalid");
            let severity = object
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or("error");
            let message = object
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let field = object
                .get("field")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let expected = object
                .get("expected")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let range = parse_proposal_range(object.get("range"));
            Some(PromptProposalDiagnostic::new(
                code, severity, message, field, expected, range,
            ))
        })
        .collect()
}

fn proposal_diagnostic_from(diagnostic: &Diagnostic) -> PromptProposalDiagnostic {
    PromptProposalDiagnostic::new(
        diagnostic.code().as_str(),
        diagnostic.severity().as_str(),
        diagnostic_message(diagnostic),
        diagnostic.field().map(str::to_owned),
        diagnostic.expected().map(str::to_owned),
        (!diagnostic.range().is_empty()).then(|| diagnostic.range().clone()),
    )
}

impl AppHandle {
    pub fn prompt_proposals_from_snapshot(
        snapshot: &SessionSnapshot,
        node: &SymbolId,
    ) -> Vec<PromptProposal> {
        prompt_proposals_from_messages(&snapshot.messages, &snapshot.prompt_decisions, node)
    }
}

fn prompt_proposals_from_messages(
    messages: &[agent::SessionMessage],
    prompt_decisions: &[PromptDecisionView],
    node: &SymbolId,
) -> Vec<PromptProposal> {
    let decisions = prompt_decisions
        .iter()
        .map(|decision| (decision.call_id.as_str(), decision.decision))
        .collect::<BTreeMap<_, _>>();
    let last_user_message = messages
        .iter()
        .rposition(|message| message.role == SessionMessageRole::User);
    let mut proposals = Vec::new();
    for (message_index, message) in messages.iter().enumerate() {
        if message.role != SessionMessageRole::Assistant {
            continue;
        }
        let calls = message
            .parts
            .iter()
            .filter_map(|part| match part {
                MessagePart::Tool { call, .. } if call.name == "propose_prompt" => Some(call),
                _ => None,
            })
            .collect::<Vec<_>>();
        let call_count = calls.len();
        for (call_position, call) in calls.into_iter().enumerate() {
            let parsed_result = call
                .result
                .as_deref()
                .and_then(|text| serde_json::from_str::<Value>(text).ok());
            let result_node = parsed_result
                .as_ref()
                .and_then(|value| value.get("node"))
                .and_then(Value::as_str);
            if let Some(result_node) = result_node
                && result_node != node.as_str()
            {
                continue;
            }
            let arguments_prompt = call
                .arguments
                .get("prompt")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let arguments_summary = call
                .arguments
                .get("summary")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|summary| !summary.is_empty())
                .map(str::to_owned);
            let result_base = parsed_result
                .as_ref()
                .and_then(|value| value.get("basePrompt"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_default();
            let result_summary = parsed_result
                .as_ref()
                .and_then(|value| value.get("summary"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|summary| !summary.is_empty())
                .map(str::to_owned);
            let mut diagnostics = parsed_result
                .as_ref()
                .map(|value| parse_proposal_diagnostics(value.get("diagnostics")))
                .unwrap_or_default();
            let mut status = if call.status == ToolStatus::Running && call.result.is_none() {
                PromptProposalStatus::Pending
            } else if call.status == ToolStatus::Interrupted {
                PromptProposalStatus::Superseded
            } else if let Some(result) = &parsed_result {
                match result.get("status").and_then(Value::as_str) {
                    Some("invalid") => PromptProposalStatus::Invalid,
                    Some("valid") => PromptProposalStatus::Valid,
                    _ if call.status == ToolStatus::Error => PromptProposalStatus::Invalid,
                    _ => PromptProposalStatus::Valid,
                }
            } else {
                PromptProposalStatus::Invalid
            };
            let has_prompt = arguments_prompt.is_some();
            let proposed_prompt = arguments_prompt.unwrap_or_default();
            if !has_prompt
                && status != PromptProposalStatus::Pending
                && status != PromptProposalStatus::Superseded
            {
                status = PromptProposalStatus::Invalid;
                diagnostics.push(PromptProposalDiagnostic::new(
                    "app.prompt_help_proposal_invalid",
                    "error",
                    "The proposal has no prompt.",
                    None,
                    None,
                    None,
                ));
            } else if parsed_result.is_none() && status == PromptProposalStatus::Invalid {
                diagnostics.push(PromptProposalDiagnostic::new(
                    "app.prompt_help_proposal_invalid",
                    "error",
                    "The proposal result could not be parsed.",
                    None,
                    None,
                    None,
                ));
            }
            if let Some(decision) = decisions.get(call.id.as_str()) {
                status = match decision {
                    PromptDecision::Accepted => PromptProposalStatus::Accepted,
                    PromptDecision::Discarded => PromptProposalStatus::Discarded,
                };
            } else {
                let superseded = call_position + 1 < call_count
                    || last_user_message.is_some_and(|last| last > message_index);
                if superseded {
                    status = PromptProposalStatus::Superseded;
                }
            }
            let proposal_node = result_node
                .and_then(|text| SymbolId::parse(text).ok())
                .unwrap_or_else(|| node.clone());
            proposals.push(PromptProposal::new(
                call.id.clone(),
                proposal_node,
                result_base,
                proposed_prompt,
                arguments_summary.or(result_summary),
                diagnostics,
                status,
            ));
        }
    }
    proposals
}

fn model_task(kind: GenerationKind) -> ModelTask {
    match kind {
        GenerationKind::Text => ModelTask::Text,
        GenerationKind::Image => ModelTask::Image,
        GenerationKind::Video => ModelTask::Video,
        GenerationKind::Audio => ModelTask::Audio,
        _ => ModelTask::Text,
    }
}

fn selected_model(
    snapshot: &SemanticSnapshot,
    kind: GenerationKind,
    params: Option<&GenerationParams>,
) -> (String, String) {
    let defaults = snapshot.manifest().model_defaults().get(model_task(kind));
    let provider = params
        .and_then(|params| params.provider())
        .or_else(|| defaults.map(|selection| selection.provider()))
        .unwrap_or("unknown");
    let model = params
        .and_then(|params| params.model())
        .or_else(|| defaults.map(|selection| selection.model()))
        .unwrap_or("unknown");
    (provider.to_owned(), model.to_owned())
}

fn format_rules_section(
    kind: GenerationKind,
    family: &str,
    model: &str,
    provider: &str,
) -> Option<FormatRulesSection> {
    if kind != GenerationKind::Video || model == TITLE_CARD_MODEL_ID {
        return None;
    }
    let reference = video_format_reference_for_model(family, model, provider);
    Some(FormatRulesSection {
        reference,
        body: format_rule_for_prompt_help(reference)?,
    })
}

fn storyboard_section(
    core: &project_model::SemanticSnapshot,
    node: &SymbolId,
) -> Option<StoryboardSection> {
    let mut nodes = core.generation_nodes().filter(|row| row.root() == node);
    if nodes.next().is_none() || nodes.next().is_some() {
        return None;
    }
    let mut sections = core
        .root_symbols()
        .filter(|row| row.category() == SymbolCategory::Document)
        .filter_map(|document| {
            let rows = storyboard_clip_rows(core.text(document.file())?, node);
            (!rows.is_empty()).then(|| StoryboardSection {
                document: document.address().to_owned(),
                rows,
            })
        });
    let section = sections.next()?;
    sections.next().is_none().then_some(section)
}

fn image_mime_type(path: &str) -> Option<&'static str> {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        _ => None,
    }
}

fn image_id_from_path(path: &str) -> String {
    path.rsplit('/')
        .next()
        .and_then(|name| name.split('.').next())
        .unwrap_or(path)
        .to_owned()
}

fn mention_media(value: &Value) -> (Option<String>, Option<String>) {
    let object = match value.as_object() {
        Some(object) => object,
        None => return (None, None),
    };
    let path = object
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    let mime_type = object
        .get("mimeType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|mime_type| !mime_type.is_empty())
        .map(str::to_owned);
    (path, mime_type)
}

fn render_turn_text(message: &UserMessage) -> String {
    let mut text = message.content.clone();
    for mention in &message.mentions {
        let token = format!("{{{{mention:{}}}}}", mention.id);
        text = text.replace(&token, &format!("@{}", mention.label));
    }
    text
}

fn render_diagnostic_line(diagnostic: &Diagnostic) -> String {
    let range = diagnostic.range();
    let range_text = if range.is_empty() {
        String::new()
    } else {
        format!("{}-{}", range.start, range.end)
    };
    format!(
        "<diagnostic code=\"{}\" severity=\"{}\" field=\"{}\" expected=\"{}\" range=\"{}\">{}</diagnostic>",
        escape_attr(diagnostic.code().as_str()),
        diagnostic.severity().as_str(),
        escape_attr(diagnostic.field().unwrap_or_default()),
        escape_attr(diagnostic.expected().unwrap_or_default()),
        range_text,
        escape_text(&diagnostic_message(diagnostic))
    )
}

fn parameter_type_name(value_type: SemanticModelParameterType) -> &'static str {
    match value_type {
        SemanticModelParameterType::Integer => "integer",
        SemanticModelParameterType::Number => "number",
        SemanticModelParameterType::Boolean => "boolean",
        SemanticModelParameterType::Text => "text",
        SemanticModelParameterType::Enumeration => "enumeration",
    }
}

fn render_schema_details(schema: Option<&SemanticModelSchema>) -> Vec<String> {
    let Some(schema) = schema else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    lines.push(format!(
        "<model_schema family=\"{}\" media_type=\"{}\" supports_vision=\"{}\" requires_prompt=\"{}\" supports_negative_prompt=\"{}\" allow_unknown_parameters=\"{}\"/>",
        escape_attr(schema.family()),
        escape_attr(schema.media_type().unwrap_or_default()),
        schema.supports_vision(),
        schema.requires_prompt(),
        schema.supports_negative_prompt(),
        schema.allow_unknown_parameters()
    ));
    for role in schema.input_roles() {
        lines.push(format!(
            "<input_role role=\"{}\" media_type=\"{}\" minimum=\"{}\" maximum=\"{}\" max_bytes=\"{}\"/>",
            role.role.as_str(),
            role.media_type.map(|media_type| media_type.as_str()).unwrap_or_default(),
            role.minimum,
            role.maximum,
            role.max_bytes.map(|bytes| bytes.to_string()).unwrap_or_default()
        ));
    }
    for pair in schema.exclusive_role_groups() {
        let left = pair
            .left
            .iter()
            .map(|role| role.as_str())
            .collect::<Vec<_>>()
            .join(",");
        let right = pair
            .right
            .iter()
            .map(|role| role.as_str())
            .collect::<Vec<_>>()
            .join(",");
        lines.push(format!(
            "<exclusive_roles left=\"{}\" right=\"{}\"/>",
            escape_attr(&left),
            escape_attr(&right)
        ));
    }
    for parameter in schema.parameters() {
        lines.push(format!(
            "<parameter key=\"{}\" type=\"{}\" required=\"{}\" default=\"{}\" allowed=\"{}\" minimum=\"{}\" maximum=\"{}\" max_characters=\"{}\"/>",
            escape_attr(parameter.key()),
            parameter_type_name(parameter.value_type()),
            parameter.required(),
            escape_attr(parameter.default_value().unwrap_or_default()),
            escape_attr(&parameter.allowed_values().join(",")),
            parameter.minimum().map(|value| value.to_string()).unwrap_or_default(),
            parameter.maximum().map(|value| value.to_string()).unwrap_or_default(),
            parameter
                .maximum_characters()
                .map(|value| value.to_string())
                .unwrap_or_default()
        ));
    }
    lines
}

fn compile_preview_section(
    result: Result<CompileResult, AppError>,
) -> Result<CompilePreviewSection, AppError> {
    match result {
        Ok(CompileResult::Ready(plan)) => {
            let compiled_text = crate::compiled_prompt(&plan).text().to_owned();
            let slots = plan
                .slots()
                .iter()
                .map(|slot| {
                    let pending = matches!(slot.source(), SlotSource::PendingUpstream { .. });
                    format!(
                        "<slot role=\"{}\" source=\"{}\" transform=\"{}\" pending=\"{}\" required=\"{}\"/>",
                        escape_attr(slot.role().as_str()),
                        escape_attr(&slot.source().identity()),
                        slot.transform().as_str(),
                        pending,
                        slot.required()
                    )
                })
                .collect::<Vec<_>>();
            let diagnostics = plan
                .diagnostics()
                .iter()
                .map(render_diagnostic_line)
                .collect::<Vec<_>>();
            Ok(CompilePreviewSection {
                status: "ready".to_owned(),
                pending_count: 0,
                diagnostics,
                compiled_text,
                slots,
                unavailable_code: None,
            })
        }
        Ok(CompileResult::Pending(requests)) => Ok(CompilePreviewSection {
            status: "pending".to_owned(),
            pending_count: requests.len(),
            diagnostics: Vec::new(),
            compiled_text: String::new(),
            slots: Vec::new(),
            unavailable_code: None,
        }),
        Ok(CompileResult::Invalid(diagnostics)) => Ok(CompilePreviewSection {
            status: "invalid".to_owned(),
            pending_count: 0,
            diagnostics: diagnostics.iter().map(render_diagnostic_line).collect(),
            compiled_text: String::new(),
            slots: Vec::new(),
            unavailable_code: None,
        }),
        Err(error) if error.code().as_str() == "app.cancelled" => Err(error),
        Err(error) => Ok(CompilePreviewSection {
            status: "unavailable".to_owned(),
            pending_count: 0,
            diagnostics: Vec::new(),
            compiled_text: String::new(),
            slots: Vec::new(),
            unavailable_code: Some(error.code().as_str().to_owned()),
        }),
        _ => Ok(CompilePreviewSection {
            status: "unavailable".to_owned(),
            pending_count: 0,
            diagnostics: Vec::new(),
            compiled_text: String::new(),
            slots: Vec::new(),
            unavailable_code: Some("project_model.model_unavailable".to_owned()),
        }),
    }
}

#[derive(Clone, Debug)]
struct StructuredInputMedia {
    path: String,
    media_type: MediaType,
    frame: Option<SelectorValue>,
}

impl StructuredInputMedia {
    fn from_resolved(media: &ResolvedMedia) -> Self {
        let frame = media.selector().filter(|selector| {
            media.media_type().is_video()
                && matches!(
                    selector,
                    SelectorValue::First
                        | SelectorValue::Last
                        | SelectorValue::Time(_)
                        | SelectorValue::Frame(_)
                        | SelectorValue::Ratio(_)
                )
        });
        Self {
            path: media.path().to_owned(),
            media_type: media.media_type(),
            frame,
        }
    }

    fn image_mime_type(&self) -> Option<&'static str> {
        match self.frame {
            Some(_) => Some("image/png"),
            None => image_mime_type(&self.path),
        }
    }

    fn image_key(&self) -> String {
        image_key(&self.path, self.frame)
    }
}

fn image_key(path: &str, frame: Option<SelectorValue>) -> String {
    match frame {
        Some(selector) => format!("{path}#{}", selector_text(selector)),
        None => path.to_owned(),
    }
}

#[derive(Clone, Debug)]
struct StructuredInputSection {
    role: String,
    target: String,
    name: String,
    media: Option<StructuredInputMedia>,
}

fn render_structured_input_line(
    input: &StructuredInputSection,
    image_ids: &BTreeMap<String, String>,
) -> String {
    let mut line = format!(
        "<input role=\"{}\" target=\"{}\" name=\"{}\"",
        escape_attr(&input.role),
        escape_attr(&input.target),
        escape_attr(&input.name)
    );
    if let Some(media) = &input.media {
        if let Some(image_id) = image_ids.get(&media.image_key()) {
            line.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id)));
        } else if media.media_type.is_image() {
            line.push_str(" lookup=\"view_reference\"");
        } else if media.media_type.is_video() {
            line.push_str(
                " lookup=\"view_reference\" frame_selectors=\"#first #last #f=0 #t=2.5s #at=50%\"",
            );
        }
    }
    line.push_str("/>\n");
    line
}

#[derive(Clone, Debug)]
struct MentionSeed {
    kind: &'static str,
    label: String,
    canvas_path: Option<String>,
    canvas_name: Option<String>,
    node_id: Option<String>,
    node_name: Option<String>,
    output_id: Option<String>,
    output_name: Option<String>,
    path: Option<String>,
    data_type: String,
    media_path: Option<String>,
    mime_type: Option<String>,
}

fn render_mention_line(seed: &MentionSeed, image_ids: &BTreeMap<String, String>) -> String {
    let mut line = format!(
        "<mention type=\"{}\" label=\"{}\" data_type=\"{}\"",
        seed.kind,
        escape_attr(&seed.label),
        escape_attr(&seed.data_type)
    );
    if let Some(canvas_path) = &seed.canvas_path {
        line.push_str(&format!(" canvas_path=\"{}\"", escape_attr(canvas_path)));
    }
    if let Some(canvas_name) = &seed.canvas_name {
        line.push_str(&format!(" canvas_name=\"{}\"", escape_attr(canvas_name)));
    }
    if let Some(node_id) = &seed.node_id {
        line.push_str(&format!(" node_id=\"{}\"", escape_attr(node_id)));
    }
    if let Some(node_name) = &seed.node_name {
        line.push_str(&format!(" node_name=\"{}\"", escape_attr(node_name)));
    }
    if let Some(output_id) = &seed.output_id {
        line.push_str(&format!(" output_id=\"{}\"", escape_attr(output_id)));
    }
    if let Some(output_name) = &seed.output_name {
        line.push_str(&format!(" output_name=\"{}\"", escape_attr(output_name)));
    }
    if let Some(path) = &seed.path {
        line.push_str(&format!(" path=\"{}\"", escape_attr(path)));
    }
    if let Some(media_path) = &seed.media_path {
        line.push_str(&format!(" media_path=\"{}\"", escape_attr(media_path)));
    }
    if let Some(mime_type) = &seed.mime_type {
        line.push_str(&format!(" mime_type=\"{}\"", escape_attr(mime_type)));
    }
    if let Some(media_path) = &seed.media_path
        && let Some(image_id) = image_ids.get(media_path)
    {
        line.push_str(&format!(" image_id=\"{}\"", escape_attr(image_id)));
    }
    line.push_str("/>");
    line
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ImagePriority {
    MentionCanvas,
    PromptReferenced,
    MentionEntity,
    NeighborShot,
    InputSlot,
}

#[derive(Clone, Debug)]
struct ImageCandidate {
    source_path: String,
    frame: Option<SelectorValue>,
    mime_type: String,
    priority: ImagePriority,
    order: usize,
}

fn add_image_candidate(
    candidates: &mut Vec<ImageCandidate>,
    source_path: String,
    frame: Option<SelectorValue>,
    mime_type: String,
    priority: ImagePriority,
    order_counter: &mut usize,
) {
    let order = *order_counter;
    *order_counter += 1;
    candidates.push(ImageCandidate {
        source_path,
        frame,
        mime_type,
        priority,
        order,
    });
}

fn add_media_candidate(
    candidates: &mut Vec<ImageCandidate>,
    media: &StructuredInputMedia,
    priority: ImagePriority,
    order_counter: &mut usize,
) {
    if let Some(mime_type) = media.image_mime_type() {
        add_image_candidate(
            candidates,
            media.path.clone(),
            media.frame,
            mime_type.to_owned(),
            priority,
            order_counter,
        );
    }
}

fn select_image_candidates(
    candidates: Vec<ImageCandidate>,
) -> (Vec<ImageCandidate>, Vec<ImageCandidate>) {
    let mut best: BTreeMap<(String, String), ImageCandidate> = BTreeMap::new();
    for candidate in candidates {
        let key = (
            image_key(&candidate.source_path, candidate.frame),
            candidate.mime_type.clone(),
        );
        let replace = match best.get(&key) {
            Some(existing) => {
                candidate.priority > existing.priority
                    || (candidate.priority == existing.priority && candidate.order < existing.order)
            }
            None => true,
        };
        if replace {
            best.insert(key, candidate);
        }
    }
    let mut selected = best.into_values().collect::<Vec<_>>();
    selected.sort_by(|left, right| {
        (left.priority, std::cmp::Reverse(left.order))
            .cmp(&(right.priority, std::cmp::Reverse(right.order)))
    });
    let dropped = if selected.len() > PROMPT_HELP_IMAGE_LIMIT {
        let drop_count = selected.len() - PROMPT_HELP_IMAGE_LIMIT;
        selected.drain(..drop_count).collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    selected.sort_by(|left, right| (left.priority, left.order).cmp(&(right.priority, right.order)));
    (selected, dropped)
}

fn add_reference_target(
    core: &project_model::SemanticSnapshot,
    target: Target,
    references: &mut Vec<ReferenceSection>,
    seen: &mut BTreeSet<String>,
    addresses: &mut Vec<String>,
    primary_priority: Option<ImagePriority>,
    candidates: &mut Vec<ImageCandidate>,
    order_counter: &mut usize,
) {
    let resolved = match resolve(core, &target) {
        Ok(resolved) => resolved,
        Err(_) => return,
    };
    let category = resolved.category();
    if !matches!(category, SymbolCategory::Entity | SymbolCategory::Variant) {
        return;
    }
    let canonical = resolved.address().to_owned();
    if !seen.insert(canonical.clone()) {
        return;
    }
    let Some(row) = core.row(&canonical) else {
        seen.remove(&canonical);
        return;
    };
    let root_address = row.root().as_str().to_owned();
    let Some(root_row) = core.row(&root_address) else {
        seen.remove(&canonical);
        return;
    };
    let mut aliases = root_row.aliases().to_vec();
    if canonical != root_address {
        for alias in row.aliases() {
            if !aliases.contains(alias) {
                aliases.push(alias.clone());
            }
        }
    }
    let referenced_description = row
        .description()
        .filter(|description| !description.is_empty())
        .map(str::to_owned);
    let referenced_media = row
        .media_source()
        .filter(|media| !media.is_empty())
        .map(str::to_owned);
    let default_address = format!("{root_address}/{}", SymbolId::DEFAULT_VARIANT);
    let mut default_address_field = None;
    let mut default_variant_name = None;
    let mut default_description = None;
    let mut default_media = None;
    if canonical != default_address
        && let Some(default_row) = core.row(&default_address)
    {
        default_variant_name = Some(default_row.display_name().to_owned());
        default_description = default_row
            .description()
            .filter(|description| {
                !description.is_empty() && Some(*description) != referenced_description.as_deref()
            })
            .map(str::to_owned);
        default_media = default_row
            .media_source()
            .filter(|media| !media.is_empty() && Some(*media) != referenced_media.as_deref())
            .map(str::to_owned);
        if default_description.is_some() || default_media.is_some() {
            default_address_field = Some(default_address.clone());
        }
    }
    let binds_primary_image_slot = target.selector().is_none() && resolved.media().is_some();
    if let Some(priority) = primary_priority
        && let Some(media) = &referenced_media
        && let Some(mime_type) = image_mime_type(media)
    {
        add_image_candidate(
            candidates,
            media.clone(),
            None,
            mime_type.to_owned(),
            priority,
            order_counter,
        );
    }
    if !addresses.contains(&canonical) {
        addresses.push(canonical.clone());
    }
    references.push(ReferenceSection {
        address: canonical,
        entity_name: root_row.display_name().to_owned(),
        variant_name: row.display_name().to_owned(),
        bare: target.selector().is_none(),
        binds_primary_image_slot,
        aliases,
        description: referenced_description,
        primary_media: referenced_media,
        referenced_image_id: None,
        default_address: default_address_field,
        default_variant_name,
        default_description,
        default_media,
        default_image_id: None,
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "reference collection shares explicit output collectors"
)]
fn collect_references_from_text(
    core: &project_model::SemanticSnapshot,
    text: &str,
    references: &mut Vec<ReferenceSection>,
    seen: &mut BTreeSet<String>,
    addresses: &mut Vec<String>,
    primary_priority: Option<ImagePriority>,
    candidates: &mut Vec<ImageCandidate>,
    order_counter: &mut usize,
) {
    if text.is_empty() {
        return;
    }
    let range = 0..text.len();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        if reference.error().is_some() {
            continue;
        }
        let Ok(target) = parse_target(reference.text()) else {
            continue;
        };
        add_reference_target(
            core,
            target,
            references,
            seen,
            addresses,
            primary_priority,
            candidates,
            order_counter,
        );
    }
}

fn collect_media_references_from_text(
    core: &project_model::SemanticSnapshot,
    text: &str,
    candidates: &mut Vec<ImageCandidate>,
    order_counter: &mut usize,
    mentions: &mut Vec<MentionSeed>,
    seen: &mut BTreeSet<String>,
) {
    if text.is_empty() {
        return;
    }
    let range = 0..text.len();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        if reference.error().is_some() {
            continue;
        }
        let Ok(target) = parse_target(reference.text()) else {
            continue;
        };
        if target.media_path().is_none() {
            continue;
        }
        let Ok(resolved) = resolve(core, &target) else {
            continue;
        };
        if resolved.category() != SymbolCategory::Media {
            continue;
        }
        let Some(media) = resolved.media() else {
            continue;
        };
        let path = media.path().to_owned();
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(mime_type) = image_mime_type(&path) else {
            continue;
        };
        add_image_candidate(
            candidates,
            path.clone(),
            None,
            mime_type.to_owned(),
            ImagePriority::MentionCanvas,
            order_counter,
        );
        mentions.push(MentionSeed {
            kind: "media",
            label: resolved.display_name().to_owned(),
            canvas_path: None,
            canvas_name: None,
            node_id: None,
            node_name: None,
            output_id: None,
            output_name: None,
            path: Some(target.as_braced()),
            data_type: "IMAGE".to_owned(),
            media_path: Some(path),
            mime_type: Some(mime_type.to_owned()),
        });
    }
}

fn collect_decision_excerpts(snapshot: &SessionSnapshot) -> Vec<String> {
    let mut excerpts = Vec::new();
    for message in &snapshot.messages {
        if message.role != SessionMessageRole::Assistant {
            continue;
        }
        for part in &message.parts {
            let MessagePart::Tool { call, .. } = part else {
                continue;
            };
            if call.name != "propose_prompt" {
                continue;
            }
            let has_decision = snapshot
                .prompt_decisions
                .iter()
                .any(|decision| decision.call_id == call.id);
            if !has_decision {
                continue;
            }
            let summary = call
                .arguments
                .get("summary")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|summary| !summary.is_empty())
                .or_else(|| {
                    call.arguments
                        .get("prompt")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|prompt| !prompt.is_empty())
                });
            if let Some(summary) = summary {
                let bounded = truncate_utf8(summary, 200);
                excerpts.push(format!(
                    "<decision_excerpt call_id=\"{}\">{}</decision_excerpt>",
                    escape_attr(&call.id),
                    escape_text(bounded)
                ));
            }
        }
    }
    excerpts
}

fn shot_link(
    core: &project_model::SemanticSnapshot,
    earlier: &SymbolRow,
    later: &SymbolRow,
) -> ShotLink {
    let target = Target::symbol(earlier.root().clone(), Vec::new());
    let mut link = ShotLink::CanvasOrder;
    for usage in core.references_in(earlier.scope(), &target) {
        if usage.path() != later.file() {
            continue;
        }
        if usage.role() != Some("sequence") {
            return ShotLink::Frame;
        }
        link = ShotLink::Sequence;
    }
    link
}

fn planned_frame(
    snapshot: &SemanticSnapshot,
    shot: &SymbolRow,
    role: &str,
    current: &SymbolId,
) -> Option<StructuredInputMedia> {
    let parsed = parse_generation_node(snapshot.text(shot.file())?, shot.revision());
    parsed
        .value()?
        .inputs()
        .iter()
        .filter(|binding| binding.role() == role)
        .find_map(|binding| {
            let target = parse_target(binding.target()).ok()?;
            if target.root() == Some(current) {
                return None;
            }
            let resolved = resolve_in_scope(snapshot.core(), shot.scope(), &target).ok()?;
            let media = StructuredInputMedia::from_resolved(resolved.media()?);
            media.image_mime_type().is_some().then_some(media)
        })
}

async fn modified_time(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<Option<SystemTime>, AppError> {
    Ok(workspace.stat(path).await?.map(|info| info.modified()))
}

async fn clip_is_newer_than_prompt(
    workspace: &Workspace,
    source: &SymbolRow,
    row: &SymbolRow,
) -> Result<bool, AppError> {
    let result_path = |row: &SymbolRow| {
        result_path_for_key(
            &NodeKey::new(row.scope().clone(), row.root().clone()),
            "json",
        )
    };
    let Some(clip) = modified_time(workspace, &result_path(source)?).await? else {
        return Ok(false);
    };
    let prompt = modified_time(workspace, &WorkspacePath::parse(row.file())?).await?;
    let own_clip = modified_time(workspace, &result_path(row)?).await?;
    Ok(prompt.max(own_clip).is_some_and(|written| {
        clip.duration_since(written)
            .is_ok_and(|gap| gap > NEWER_CLIP_TOLERANCE)
    }))
}

async fn collect_neighbor_shots(
    workspace: &Workspace,
    snapshot: &SemanticSnapshot,
    row: &SymbolRow,
) -> Result<Vec<NeighborShotSection>, AppError> {
    let core = snapshot.core();
    let shots = film_ordered_shots(workspace, core, row.scope()).await?;
    let Some(position) = shots.iter().position(|shot| shot.root() == row.root()) else {
        return Ok(Vec::new());
    };
    let default_model = snapshot
        .manifest()
        .model_defaults()
        .get(ModelTask::Video)
        .map_or("unknown", |selection| selection.model());
    let previous = position.checked_sub(1).and_then(|index| shots.get(index));
    let next = shots.get(position + 1);
    let neighbors = previous
        .map(|shot| (*shot, true))
        .into_iter()
        .chain(next.map(|shot| (*shot, false)));
    let mut sections = Vec::new();
    for (shot, is_previous) in neighbors {
        let (tag, frame_name, selector, planned_role) = if is_previous {
            ("previous_shot", "last", SelectorValue::Last, "last-frame")
        } else {
            ("next_shot", "first", SelectorValue::First, "first-frame")
        };
        let link = if is_previous {
            shot_link(core, shot, row)
        } else {
            shot_link(core, row, shot)
        };
        let clip = core
            .output_media_in(&NodeKey::new(shot.scope().clone(), shot.root().clone()))
            .filter(|(_, media_type)| media_type.is_video());
        let frame = clip
            .filter(|_| is_previous || link != ShotLink::Frame)
            .map(|(path, media_type)| StructuredInputMedia {
                path: path.to_owned(),
                media_type,
                frame: Some(selector),
            })
            .or_else(|| planned_frame(snapshot, shot, planned_role, row.root()));
        sections.push(NeighborShotSection {
            tag,
            id: shot.root().as_str().to_owned(),
            name: shot.display_name().to_owned(),
            model: shot
                .generation_params()
                .and_then(|params| params.model())
                .unwrap_or(default_model)
                .to_owned(),
            link,
            clip_ready: clip.is_some(),
            clip_newer_than_prompt: is_previous
                && clip.is_some()
                && clip_is_newer_than_prompt(workspace, shot, row).await?,
            frame_name,
            frame,
            image_id: None,
            prompt: shot.generation_prompt().unwrap_or_default().to_owned(),
        });
    }
    Ok(sections)
}

async fn snapshot_video_frame(
    handle: &AppHandle,
    store: &WorkspaceAttachmentStore,
    workspace_id: WorkspaceId,
    path: &str,
    selector: SelectorValue,
    cancel: &CancellationToken,
) -> Result<MentionMedia, AppError> {
    let (workspace, root): (Workspace, WorkspaceRoot) = handle.current_project()?;
    let path = WorkspacePath::parse(path)?;
    let digest = workspace.digest_file(&path, cancel).await?;
    let facts = probe_reference_video_facts(handle, &root, &path, digest.blake3(), cancel).await?;
    let location = select_reference_video_frame(Some(selector), &facts)?;
    let bytes =
        extract_reference_video_frame(handle, &root, &path, digest.blake3(), location, cancel)
            .await?;
    let image = store
        .publish(
            workspace_id,
            ImageInput {
                id: String::new(),
                bytes,
                mime_type: "image/png".to_owned(),
                max_send_bytes: None,
            },
            cancel.clone(),
        )
        .await?;
    Ok(MentionMedia::new(image.path, image.mime_type))
}

pub(crate) async fn build_turn_context(
    handle: &AppHandle,
    node: &SymbolId,
    live_prompt: &str,
    message: &mut UserMessage,
    turn: &PromptHelpTurn,
    snapshot: &SemanticSnapshot,
    session_snapshot: &SessionSnapshot,
) -> Result<(String, Vec<ImageReference>), AppError> {
    let core = snapshot.core();
    let Some(row) = prompt_help_row(core, node) else {
        return Err(app_error("app.prompt_help_target_missing"));
    };
    if row.category() != SymbolCategory::GenerationNode {
        return Err(app_error("app.prompt_help_target_missing"));
    }
    let node_source = snapshot.text(row.file()).unwrap_or_default();
    let parsed_node = parse_generation_node(node_source, row.revision());
    let node_value = parsed_node.value();
    let kind = row.generation_kind().unwrap_or(GenerationKind::Text);
    let params = node_value
        .map(|node| node.params())
        .or_else(|| row.generation_params());
    let defaults = snapshot.manifest().creative_defaults();
    let language = params
        .and_then(|params| params.get("language"))
        .unwrap_or_else(|| defaults.language())
        .to_owned();
    let aspect_ratio = params
        .and_then(|params| params.get("aspect-ratio"))
        .unwrap_or_else(|| defaults.aspect_ratio())
        .to_owned();
    let resolution = params
        .and_then(|params| params.get("resolution"))
        .unwrap_or_else(|| defaults.resolution())
        .to_owned();
    let fps = params
        .and_then(|params| params.get("fps"))
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(defaults.fps());
    let (provider, model) = selected_model(snapshot, kind, params);
    let node_key = project_model::NodeKey::new(row.scope().clone(), node.clone());
    let schema = handle.semantic_node_schema_in_runtime(&node_key).await;
    let schema_details = render_schema_details(schema.as_ref());
    let family = schema
        .as_ref()
        .map(|schema| schema.family().to_owned())
        .unwrap_or_default();
    let prompt_slot_syntax = schema
        .as_ref()
        .map(|schema| serde_json::to_string(schema.prompt_slot_syntax()).unwrap_or_default())
        .unwrap_or_default();
    let schema_available = schema.is_some();
    let node_id = node.as_str().to_owned();
    let node_canvas_attr = crate::semantic_canvas::canvas_id(row.scope())
        .map(|canvas| format!(" canvas=\"{}\"", escape_attr(canvas.as_str())))
        .unwrap_or_default();
    let row_name = row.display_name().to_owned();
    let row_locked = row.generation_locked();

    let mut candidates = Vec::new();
    let mut order_counter = 0usize;
    let mut structured_inputs = Vec::new();
    if let Some(node_value) = node_value {
        for binding in node_value.inputs() {
            let resolved = parse_target(binding.target()).ok().and_then(|target| {
                project_model::resolve_in_scope(core, row.scope(), &target).ok()
            });
            let name = resolved
                .as_ref()
                .map(|target| target.display_name().to_owned())
                .unwrap_or_default();
            let media = resolved
                .as_ref()
                .and_then(|resolved| resolved.media())
                .map(StructuredInputMedia::from_resolved);
            if let Some(media) = &media {
                add_media_candidate(
                    &mut candidates,
                    media,
                    ImagePriority::InputSlot,
                    &mut order_counter,
                );
            }
            structured_inputs.push(StructuredInputSection {
                role: binding.role().to_owned(),
                target: binding.target().to_owned(),
                name,
                media,
            });
        }
    }

    let (workspace, _) = handle.semantic_workspace()?;
    let mut neighbor_shots = Vec::new();
    if kind == GenerationKind::Video {
        match collect_neighbor_shots(&workspace, snapshot, row).await {
            Ok(shots) => neighbor_shots = shots,
            Err(error) => logging::debug!(
                error.code = %error.code(),
                "app.prompt_help_neighbor_shots_unavailable"
            ),
        }
    }
    for media in neighbor_shots.iter().filter_map(|shot| shot.frame.as_ref()) {
        add_media_candidate(
            &mut candidates,
            media,
            ImagePriority::NeighborShot,
            &mut order_counter,
        );
    }

    let mut references = Vec::new();
    let mut seen_references = BTreeSet::new();
    let mut reference_addresses = Vec::new();
    collect_references_from_text(
        core,
        live_prompt,
        &mut references,
        &mut seen_references,
        &mut reference_addresses,
        Some(ImagePriority::PromptReferenced),
        &mut candidates,
        &mut order_counter,
    );
    let turn_text = render_turn_text(message);
    collect_references_from_text(
        core,
        &turn_text,
        &mut references,
        &mut seen_references,
        &mut reference_addresses,
        Some(ImagePriority::MentionEntity),
        &mut candidates,
        &mut order_counter,
    );

    let mut templates = Vec::new();
    let mut template_ids = Vec::new();
    let mut mention_seeds = Vec::new();
    let mut seen_media_mentions = BTreeSet::new();
    collect_media_references_from_text(
        core,
        &turn_text,
        &mut candidates,
        &mut order_counter,
        &mut mention_seeds,
        &mut seen_media_mentions,
    );
    let mut mention_addresses = Vec::new();
    for (index, mention) in message.mentions.iter().enumerate() {
        match &mention.source {
            MentionSource::Template { id, template_kind } => {
                let body = mention.value.as_str().unwrap_or_default().to_owned();
                collect_references_from_text(
                    core,
                    &body,
                    &mut references,
                    &mut seen_references,
                    &mut reference_addresses,
                    None,
                    &mut candidates,
                    &mut order_counter,
                );
                templates.push(TemplateSection {
                    mention_index: index,
                    id: id.clone(),
                    kind: template_kind.clone(),
                    scope: "unknown".to_owned(),
                    body,
                });
                if !template_ids.contains(id) {
                    template_ids.push(id.clone());
                }
            }
            MentionSource::Canvas {
                canvas_id,
                canvas_name,
                node_id,
                node_name,
                output_id,
                output_name,
            } => {
                let (media_path, mime_type) = mention_media(&mention.value);
                if mention.data_type == "REFERENCE"
                    && let Some(value) = mention.value.as_str()
                    && let Ok(target) = parse_target(value)
                {
                    add_reference_target(
                        core,
                        target,
                        &mut references,
                        &mut seen_references,
                        &mut reference_addresses,
                        Some(ImagePriority::MentionEntity),
                        &mut candidates,
                        &mut order_counter,
                    );
                }
                let resolved_mime = mime_type.clone().or_else(|| {
                    media_path
                        .as_deref()
                        .and_then(image_mime_type)
                        .map(str::to_owned)
                });
                if let Some(path) = &media_path
                    && let Some(mime) = &resolved_mime
                    && mime.starts_with("image/")
                {
                    add_image_candidate(
                        &mut candidates,
                        path.clone(),
                        None,
                        mime.clone(),
                        ImagePriority::MentionCanvas,
                        &mut order_counter,
                    );
                }
                let mention_address = match output_id {
                    Some(output) => format!("canvas:{canvas_id}#{node_id}/{output}"),
                    None => format!("canvas:{canvas_id}#{node_id}"),
                };
                if !mention_addresses.contains(&mention_address) {
                    mention_addresses.push(mention_address);
                }
                mention_seeds.push(MentionSeed {
                    kind: "canvas",
                    label: mention.label.clone(),
                    canvas_path: Some(canvas_id.clone()),
                    canvas_name: Some(canvas_name.clone()),
                    node_id: Some(node_id.clone()),
                    node_name: Some(node_name.clone()),
                    output_id: output_id.clone(),
                    output_name: output_name.clone(),
                    path: None,
                    data_type: mention.data_type.clone(),
                    media_path,
                    mime_type: resolved_mime,
                });
            }
            MentionSource::Asset { path } => {
                let (media_path, mime_type) = mention_media(&mention.value);
                mention_seeds.push(MentionSeed {
                    kind: "asset",
                    label: mention.label.clone(),
                    canvas_path: None,
                    canvas_name: None,
                    node_id: None,
                    node_name: None,
                    output_id: None,
                    output_name: None,
                    path: Some(path.clone()),
                    data_type: mention.data_type.clone(),
                    media_path,
                    mime_type,
                });
            }
        }
    }
    if !templates.is_empty() {
        let catalog = match handle.list_templates_in_runtime().await {
            Ok(catalog) => catalog,
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "app.template_read_unavailable"
                );
                Vec::new()
            }
        };
        let scopes = catalog
            .into_iter()
            .map(|entry| (entry.id().to_owned(), entry.scope().as_str().to_owned()))
            .collect::<BTreeMap<_, _>>();
        for template in &mut templates {
            if let Some(scope) = scopes.get(&template.id) {
                template.scope = scope.clone();
            }
        }
    }

    let mut style_rows = core
        .root_symbols()
        .filter(|row| {
            row.category() == SymbolCategory::Entity && row.entity_kind() == Some(EntityKind::Style)
        })
        .collect::<Vec<_>>();
    style_rows.sort_by(|left, right| left.address().cmp(right.address()));
    let mut style_entities = Vec::new();
    for style_row in style_rows {
        let media = style_row
            .media_source()
            .filter(|media| !media.is_empty())
            .map(str::to_owned);
        style_entities.push(StyleSection {
            address: style_row.address().to_owned(),
            name: style_row.display_name().to_owned(),
            aliases: style_row.aliases().to_vec(),
            description: style_row
                .description()
                .filter(|description| !description.is_empty())
                .map(str::to_owned),
            media,
            image_id: None,
        });
    }

    let compile_preview = compile_preview_section(
        handle
            .preview_compilation_for_prompt_inner(
                node_key.clone(),
                live_prompt.to_owned(),
                CancellationToken::new(),
            )
            .await,
    )?;

    let decisions = session_snapshot
        .prompt_decisions
        .iter()
        .map(|decision| {
            format!(
                "<decision call_id=\"{}\" decision=\"{}\" node=\"{}\"/>",
                escape_attr(&decision.call_id),
                decision.decision.as_str(),
                escape_attr(&decision.node)
            )
        })
        .collect::<Vec<_>>();
    let decision_excerpts = collect_decision_excerpts(session_snapshot);
    let skill_name = prompt_help_skill_name(kind);
    let skill = crate::builtin_assets::find_builtin_skill(skill_name);
    let skill_body = skill
        .map(|skill| skill.content.to_owned())
        .unwrap_or_default();
    let format_rules = format_rules_section(kind, &family, &model, &provider);
    let storyboard = (kind == GenerationKind::Video)
        .then(|| storyboard_section(core, node))
        .flatten();

    let (selected_images, dropped_images) = select_image_candidates(candidates);
    let mut image_omissions = dropped_images
        .into_iter()
        .map(|candidate| {
            format!(
                "<image_omitted path=\"{}\" reason=\"cap\"/>",
                escape_attr(&image_key(&candidate.source_path, candidate.frame))
            )
        })
        .collect::<Vec<_>>();
    let (root, project_id) = {
        let state = handle.state();
        let project = state.project()?;
        (project.root.clone(), project.id)
    };
    let workspace_id =
        WorkspaceId::parse(&format!("project-{project_id}")).map_err(AppError::from)?;
    let store = WorkspaceAttachmentStore::new(root, workspace_id.clone());
    let cancel = CancellationToken::new();
    let mut images: Vec<ImageReference> = Vec::new();
    let mut image_ids_by_path: BTreeMap<String, String> = BTreeMap::new();
    for candidate in selected_images {
        let key = image_key(&candidate.source_path, candidate.frame);
        let stored = match candidate.frame {
            Some(selector) => {
                snapshot_video_frame(
                    handle,
                    &store,
                    workspace_id.clone(),
                    &candidate.source_path,
                    selector,
                    &cancel,
                )
                .await
            }
            None => store
                .snapshot_media(
                    workspace_id.clone(),
                    MentionMedia::new(candidate.source_path, candidate.mime_type),
                    cancel.clone(),
                )
                .await
                .map_err(AppError::from),
        };
        match stored {
            Ok(stored) => {
                let stored_path = WorkspacePath::parse(&stored.path)?;
                let bytes = match workspace.stat(&stored_path).await {
                    Ok(Some(info)) => info.size(),
                    Ok(None) => 0,
                    Err(error) => {
                        logging::debug!(
                            error.code = %AppError::from(error).code(),
                            "app.prompt_help_attachment_stat_failed"
                        );
                        0
                    }
                };
                let id = image_id_from_path(&stored.path);
                image_ids_by_path.insert(key.clone(), id.clone());
                if !images.iter().any(|image| image.id == id) {
                    images.push(ImageReference {
                        id,
                        path: stored.path,
                        source_path: key,
                        mime_type: stored.mime_type,
                        bytes,
                        note: None,
                    });
                }
            }
            Err(error) if matches!(error.code().as_str(), "agent.cancelled" | "app.cancelled") => {
                return Err(error);
            }
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "app.prompt_help_image_unavailable"
                );
                image_omissions.push(format!(
                    "<image_omitted path=\"{}\" reason=\"unavailable\"/>",
                    escape_attr(&key)
                ));
            }
        }
    }
    for reference in &mut references {
        if let Some(path) = &reference.primary_media {
            reference.referenced_image_id = image_ids_by_path.get(path).cloned();
        }
        if let Some(path) = &reference.default_media {
            reference.default_image_id = image_ids_by_path.get(path).cloned();
        }
    }
    for shot in &mut neighbor_shots {
        shot.image_id = shot
            .frame
            .as_ref()
            .and_then(|media| image_ids_by_path.get(&media.image_key()).cloned());
    }
    for style in &mut style_entities {
        style.image_id = style
            .media
            .as_ref()
            .and_then(|path| image_ids_by_path.get(path).cloned());
    }
    let mut inputs_section = String::new();
    for input in &structured_inputs {
        inputs_section.push_str(&render_structured_input_line(input, &image_ids_by_path));
    }
    let mut node_section = String::new();
    node_section.push_str(&format!(
        "<node id=\"{}\"{} name=\"{}\" kind=\"{}\" provider=\"{}\" model=\"{}\" family=\"{}\" prompt_slot_syntax=\"{}\" aspect_ratio=\"{}\" resolution=\"{}\" fps=\"{}\" language=\"{}\" locked=\"{}\" schema_available=\"{}\">\n",
        escape_attr(&node_id),
        node_canvas_attr,
        escape_attr(&row_name),
        escape_attr(kind_name(kind)),
        escape_attr(&provider),
        escape_attr(&model),
        escape_attr(&family),
        escape_attr(&prompt_slot_syntax),
        escape_attr(&aspect_ratio),
        escape_attr(&resolution),
        fps,
        escape_attr(&language),
        row_locked,
        schema_available
    ));
    node_section.push_str("<inputs>\n");
    node_section.push_str(&inputs_section);
    node_section.push_str("</inputs>\n</node>\n");
    let mentions = mention_seeds
        .iter()
        .map(|seed| render_mention_line(seed, &image_ids_by_path))
        .collect::<Vec<_>>();
    let mut turn_references = reference_addresses;
    for address in mention_addresses {
        if !turn_references.contains(&address) {
            turn_references.push(address);
        }
    }
    let input = PromptHelpPackInput {
        project_language: language.clone(),
        node_section,
        current_prompt: live_prompt.to_owned(),
        compile_preview,
        turn_intent: turn.intent().as_str().to_owned(),
        turn_text,
        turn_references,
        turn_templates: template_ids,
        skill_name: skill_name.to_owned(),
        skill_body,
        format_rules,
        decisions,
        decision_excerpts,
        references,
        storyboard,
        neighbor_shots,
        templates,
        aspect_ratio,
        resolution,
        fps,
        language,
        style_entities,
        schema_details,
        mentions,
        image_omissions,
    };
    let built = build_prompt_help_pack(&input);
    for decision in built.templates {
        if let Some(AgentMention {
            source: MentionSource::Template { .. },
            value,
            ..
        }) = message.mentions.get_mut(decision.mention_index)
        {
            *value = Value::String(decision.body);
        }
    }
    Ok((built.text, images))
}

fn kind_name(kind: GenerationKind) -> &'static str {
    match kind {
        GenerationKind::Text => "text",
        GenerationKind::Image => "image",
        GenerationKind::Video => "video",
        GenerationKind::Audio => "audio",
        _ => "text",
    }
}

fn prompt_help_skill_name(kind: GenerationKind) -> &'static str {
    if kind == GenerationKind::Video {
        "video-prompting"
    } else {
        "image-prompting"
    }
}

pub(crate) async fn build_frozen_context(
    handle: &AppHandle,
    node: &SymbolId,
    message: &mut UserMessage,
    turn: &PromptHelpTurn,
    semantic_snapshot: &SemanticSnapshot,
    session_snapshot: &SessionSnapshot,
) -> Result<FrozenProjectContext, AppError> {
    let (context_text, prompt_images) = build_turn_context(
        handle,
        node,
        turn.live_prompt(),
        message,
        turn,
        semantic_snapshot,
        session_snapshot,
    )
    .await?;
    build_frozen_context_from_parts(
        handle,
        semantic_snapshot,
        message,
        session_snapshot.session_id.as_str(),
        context_text,
        prompt_images,
    )
    .await
}

pub(crate) async fn build_frozen_context_from_parts(
    handle: &AppHandle,
    semantic_snapshot: &SemanticSnapshot,
    message: &UserMessage,
    session_id: &str,
    context_text: String,
    prompt_images: Vec<ImageReference>,
) -> Result<FrozenProjectContext, AppError> {
    let overview = project_overview_value(semantic_snapshot);
    let mut cards = agent_cards(semantic_snapshot, message);
    annotate_media_cards(handle, &mut cards).await;
    let semantic = handle.semantic_project()?;
    let epoch = format!(
        "{}:{}:{}",
        semantic.epoch().project().as_str(),
        semantic.epoch().session(),
        session_id
    );
    Ok(
        FrozenProjectContext::new(CHEAT_SHEET.to_owned(), overview, cards)
            .with_epoch(epoch)
            .with_images(prompt_images)
            .with_prompt_help_context(context_text),
    )
}

pub(crate) fn unavailable_prompt_help_context(node: &str, reason: &str) -> String {
    format!(
        "<prompt_help_context>\n<node_unavailable node=\"{}\" reason=\"{}\">The target generation node is unavailable; do not propose a prompt.</node_unavailable>\n</prompt_help_context>",
        escape_attr(node),
        escape_attr(reason)
    )
}

pub(crate) fn prompt_help_run_context(
    handle: &AppHandle,
    session: &SessionHandle,
    turn: Option<&PromptHelpTurn>,
) -> Option<PromptHelpRunContext> {
    let node_id = session.file().prompt_help_node()?;
    let node = SymbolId::parse(node_id).ok()?;
    let base_prompt = match turn {
        Some(turn) if turn.node() == &node => turn.live_prompt().to_owned(),
        _ => handle
            .semantic_snapshot()
            .ok()
            .and_then(|snapshot| {
                prompt_help_row(snapshot.core(), &node)
                    .and_then(|row| row.generation_prompt())
                    .map(str::to_owned)
            })
            .unwrap_or_default(),
    };
    Some(PromptHelpRunContext { node, base_prompt })
}

fn push_unique_diagnostic(
    diagnostics: &mut Vec<PromptProposalDiagnostic>,
    diagnostic: PromptProposalDiagnostic,
) {
    let duplicate = diagnostics.iter().any(|existing| {
        existing.code() == diagnostic.code()
            && existing.message() == diagnostic.message()
            && existing.field() == diagnostic.field()
            && existing.range() == diagnostic.range()
    });
    if !duplicate {
        diagnostics.push(diagnostic);
    }
}

#[derive(Clone, Debug)]
struct PromptRules {
    syntax: PromptSlotSyntax,
    minimax_format: bool,
    minimax_h3: bool,
    english_body: bool,
    video: bool,
    first_frame: bool,
    last_frame: bool,
    reference_inputs: bool,
    storyboard_rows: Vec<StoryboardRow>,
}

#[derive(Clone, Debug)]
struct CompiledPromptFacts {
    text: String,
    image_roles: Vec<InputRole>,
    has_references: bool,
}

impl CompiledPromptFacts {
    fn from_plan(plan: &CompilePlan) -> Self {
        let mut text = String::new();
        for part in plan.prompt() {
            match part {
                PromptPart::Text(value) => text.push_str(value),
                _ => text.push(' '),
            }
        }
        Self {
            text,
            image_roles: plan
                .ordered_image_slots()
                .into_iter()
                .map(|slot| slot.role())
                .collect(),
            has_references: plan.slots().iter().any(|slot| !is_frame_role(slot.role())),
        }
    }
}

fn is_frame_role(role: InputRole) -> bool {
    matches!(role, InputRole::FirstFrame | InputRole::LastFrame)
}

fn is_minimax_h3(format: &str, family: &str, model: &str) -> bool {
    format == MINIMAX_H3_FORMAT && format!("{family} {model}").to_lowercase().contains("h3")
}

fn collect_prompt_rules(
    snapshot: &SemanticSnapshot,
    row: &SymbolRow,
    schema: Option<&SemanticModelSchema>,
) -> Option<PromptRules> {
    let kind = row.generation_kind()?;
    let media_type = match kind {
        GenerationKind::Text => return None,
        GenerationKind::Image => providers::MediaType::Image,
        GenerationKind::Video => providers::MediaType::Video,
        GenerationKind::Audio => providers::MediaType::Audio,
        _ => return None,
    };
    let (provider, model) = selected_model(snapshot, kind, row.generation_params());
    if model == TITLE_CARD_MODEL_ID {
        return None;
    }
    let family = schema.map(SemanticModelSchema::family).unwrap_or_default();
    let syntax = schema
        .map(|schema| schema.prompt_slot_syntax().clone())
        .unwrap_or_else(|| {
            ModelParameterSchema::new(&provider, &model, family, media_type)
                .effective_prompt_slot_syntax()
        });
    let video = kind == GenerationKind::Video;
    let format = if video {
        video_format_reference_for_model(family, &model, &provider)
    } else {
        ""
    };
    let minimax_h3 = is_minimax_h3(format, family, &model);
    let node = parse_generation_node(
        snapshot.text(row.file()).unwrap_or_default(),
        row.revision(),
    );
    let roles = node
        .value()
        .map(|node| {
            node.inputs()
                .iter()
                .filter_map(|input| InputRole::parse(input.role()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(PromptRules {
        syntax,
        minimax_format: format == MINIMAX_H3_FORMAT,
        minimax_h3,
        english_body: minimax_h3 || format == GEMINI_OMNI_FORMAT,
        video,
        first_frame: roles.contains(&InputRole::FirstFrame),
        last_frame: roles.contains(&InputRole::LastFrame),
        reference_inputs: roles
            .iter()
            .any(|role| role.media_type().is_some() && !is_frame_role(*role)),
        storyboard_rows: video
            .then(|| storyboard_section(snapshot.core(), row.root()))
            .flatten()
            .map(|section| section.rows)
            .unwrap_or_default(),
    })
}

fn prompt_rule_diagnostic(
    code: &str,
    severity: &str,
    message: impl Into<String>,
    expected: impl Into<String>,
    range: Option<Range<usize>>,
) -> PromptProposalDiagnostic {
    PromptProposalDiagnostic::new(
        code,
        severity,
        message,
        Some("prompt".to_owned()),
        Some(expected.into()),
        range,
    )
}

fn blank_range(text: &mut String, range: Range<usize>) {
    let blanks = " ".repeat(range.len());
    text.replace_range(range, &blanks);
}

fn unquoted_prose(text: &str) -> String {
    let mut prose = text.to_owned();
    let range = 0..text.len();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        blank_range(&mut prose, reference.span());
    }
    blank_quotations(&mut prose);
    prose
}

fn blank_quotations(prose: &mut String) {
    for (open, close) in QUOTATION_MARKS {
        let mut cursor = 0;
        while let Some(start) = prose
            .get(cursor..)
            .and_then(|rest| rest.find(open))
            .map(|offset| cursor + offset)
        {
            let body = start + open.len();
            let Some(end) = prose
                .get(body..)
                .and_then(|rest| rest.find(close))
                .map(|offset| body + offset)
            else {
                break;
            };
            let spans_lines = prose
                .get(body..end)
                .is_some_and(|quoted| quoted.contains('\n'));
            let follows_digit = prose.get(..start).is_some_and(|before| {
                before.ends_with(|character: char| character.is_ascii_digit())
            });
            if open == close && (spans_lines || follows_digit) {
                cursor = body;
                continue;
            }
            cursor = end + close.len();
            blank_range(prose, start..cursor);
        }
    }
}

fn is_quoted(prompt: &str, range: Range<usize>) -> bool {
    let mut prose = prompt.to_owned();
    blank_quotations(&mut prose);
    prose
        .get(range)
        .is_some_and(|text| !text.is_empty() && text.trim().is_empty())
}

fn is_cjk(character: char) -> bool {
    matches!(
        character,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn first_cjk_run(prose: &str) -> Option<Range<usize>> {
    let start = prose.find(is_cjk)?;
    let length = prose
        .get(start..)?
        .chars()
        .take_while(|character| is_cjk(*character))
        .map(char::len_utf8)
        .sum::<usize>();
    Some(start..start + length)
}

fn native_marker_ranges(prompt: &str, rules: &PromptRules) -> Vec<Range<usize>> {
    let lowered = prompt.to_ascii_lowercase();
    let templates = [
        PromptSlotSyntax::ref_brace(),
        PromptSlotSyntax::picture_tag(),
        PromptSlotSyntax::kling_tag(),
        rules.syntax.clone(),
    ]
    .into_iter()
    .flat_map(|syntax| [syntax.image, syntax.video, syntax.audio])
    .flatten()
    .map(|template| template.to_ascii_lowercase())
    .filter(|template| template.starts_with(['<', '{']))
    .chain(CONTROL_STRINGS.map(str::to_owned))
    .collect::<BTreeSet<_>>();
    let frame_pictures = if rules.minimax_h3 || rules.syntax == PromptSlotSyntax::picture_tag() {
        usize::from(rules.first_frame) + usize::from(rules.last_frame)
    } else {
        0
    };
    let mut ranges = Vec::new();
    for template in &templates {
        let Some((prefix, suffix)) = template.split_once("{n}") else {
            ranges.extend(
                lowered
                    .match_indices(template.as_str())
                    .map(|(start, marker)| start..start + marker.len()),
            );
            continue;
        };
        for (start, _) in lowered.match_indices(prefix) {
            let number_start = start + prefix.len();
            let rest = lowered.get(number_start..).unwrap_or_default();
            let after = rest.trim_start_matches(|character: char| {
                character.is_ascii_digit() || character == 'n'
            });
            let number = rest.strip_suffix(after).unwrap_or_default();
            if number.is_empty() || !after.starts_with(suffix) {
                continue;
            }
            let names_bound_frame = prefix == "<picture "
                && number
                    .parse::<usize>()
                    .is_ok_and(|number| (1..=frame_pictures).contains(&number));
            if !names_bound_frame {
                ranges.push(start..number_start + number.len() + suffix.len());
            }
        }
    }
    ranges.sort_by_key(|range| range.start);
    ranges
}

fn frame_sentence_diagnostic(
    prompt: &str,
    rules: &PromptRules,
) -> Option<PromptProposalDiagnostic> {
    let sentence = match (rules.first_frame, rules.last_frame) {
        (true, true) => BOTH_FRAMES_SENTENCE,
        (true, false) => FIRST_FRAME_SENTENCE,
        (false, true) => LAST_FRAME_SENTENCE,
        (false, false) => {
            let (start, opening) = FRAME_SENTENCE_OPENINGS
                .iter()
                .find_map(|opening| prompt.find(opening).map(|start| (start, opening)))?;
            return Some(prompt_rule_diagnostic(
                "app.prompt_help_frame_line",
                "error",
                "The prompt has a frame alignment line, but the node has no first-frame or last-frame input. Remove the line.",
                "no frame alignment line",
                Some(start..start + opening.len()),
            ));
        }
    };
    let opening = sentence
        .split_once(" (from")
        .map_or(sentence, |(opening, _)| opening);
    let followed_by_blank_line = prompt
        .lines()
        .nth(1)
        .is_some_and(|line| line.trim().is_empty());
    let first_line = prompt.lines().next().unwrap_or_default();
    let has_placeholder = FRAME_SENTENCE_PLACEHOLDERS
        .iter()
        .any(|placeholder| first_line.contains(placeholder));
    if prompt.starts_with(opening) && followed_by_blank_line && !has_placeholder {
        return None;
    }
    let replacement = if sentence.contains("S.SS") {
        " Replace N with the number of the final shot and S.SS with the exact duration in seconds."
    } else {
        ""
    };
    Some(prompt_rule_diagnostic(
        "app.prompt_help_frame_line",
        "error",
        format!(
            "The node has a frame input, so the prompt must start with this sentence, followed by one empty line: {sentence}{replacement}"
        ),
        sentence,
        None,
    ))
}

fn english_body_diagnostic(
    prompt: &str,
    prose: &str,
    compiled: Option<&CompiledPromptFacts>,
) -> Option<PromptProposalDiagnostic> {
    const EXPECTED: &str = "English prose, with other languages only in <d>[Chinese] ...</d> or quoted dialogue and on-screen text";
    if let Some(range) = first_cjk_run(prose) {
        let text = prompt.get(range.clone()).unwrap_or_default();
        return Some(prompt_rule_diagnostic(
            "app.prompt_help_english_body",
            "error",
            format!(
                "This model needs an English prompt body, but \"{text}\" is outside dialogue and quoted on-screen text. Self-hosted H3 and Gemini Omni do not translate it. Write it in English."
            ),
            EXPECTED,
            Some(range),
        ));
    }
    let compiled = compiled?;
    let range = first_cjk_run(&unquoted_prose(&compiled.text))?;
    let text = compiled.text.get(range).unwrap_or_default();
    Some(prompt_rule_diagnostic(
        "app.prompt_help_english_body",
        "error",
        format!(
            "This model needs an English prompt body, but a reference expands to \"{text}\" in the compiled prompt. Replace the bare reference with @{{entity#image}} plus an English anchor phrase, or with @{{entity#anchor}} when the entity has an English anchor."
        ),
        EXPECTED,
        None,
    ))
}

fn key_order_diagnostic(
    prompt: &str,
    rules: &PromptRules,
    compiled: Option<&CompiledPromptFacts>,
) -> Option<PromptProposalDiagnostic> {
    let range = 0..prompt.len();
    let has_references = compiled.map_or_else(
        || {
            rules.reference_inputs
                || scan_references(prompt, std::slice::from_ref(&range))
                    .next()
                    .is_some()
        },
        |compiled| compiled.has_references,
    );
    let expected: &[&str] = if has_references && !rules.first_frame && !rules.last_frame {
        &REFERENCE_KEYS
    } else {
        &PLAIN_KEYS
    };
    let found = prompt
        .lines()
        .filter_map(|line| {
            let (key, _) = line.split_once(':')?;
            REFERENCE_KEYS
                .iter()
                .chain(&PLAIN_KEYS)
                .copied()
                .find(|known| *known == key.trim())
        })
        .collect::<Vec<_>>();
    (found != expected).then(|| {
        prompt_rule_diagnostic(
            "app.prompt_help_key_order",
            "warning",
            "The top-level keys do not match the node's inputs: reference inputs take six keys; no references, or a frame input, take three.",
            expected.join(", "),
            None,
        )
    })
}

fn reference_order_diagnostics(
    prose: &str,
    compiled: &CompiledPromptFacts,
) -> Vec<PromptProposalDiagnostic> {
    let prose = prose.to_ascii_lowercase();
    let count = compiled.image_roles.len();
    let mut diagnostics = Vec::new();
    for (index, ordinal) in ORDINALS.iter().enumerate() {
        let Some(range) = ["image", "picture"].iter().find_map(|noun| {
            let phrase = format!("{ordinal} reference {noun}");
            prose.find(&phrase).map(|start| start..start + phrase.len())
        }) else {
            continue;
        };
        let problem = match compiled.image_roles.get(index) {
            None => format!("only {count} image(s) are bound"),
            Some(role) if is_frame_role(*role) => {
                format!("image {} is the {} input", index + 1, role.as_str())
            }
            Some(_) => continue,
        };
        diagnostics.push(prompt_rule_diagnostic(
            "app.prompt_help_reference_order",
            "warning",
            format!("The prompt names the {ordinal} reference image, but {problem}."),
            "ordinals counted in delivery order: first frame, last frame, then references as they first appear",
            Some(range),
        ));
    }
    diagnostics
}

fn is_short_visual_task(task: &str) -> bool {
    let length = if task.chars().any(is_cjk) {
        task.chars().count()
    } else {
        task.split_whitespace().count()
    };
    length <= SHORT_VISUAL_TASK_LENGTH
}

fn visual_task_diagnostics(
    prompt: &str,
    prose: &str,
    rows: &[StoryboardRow],
) -> Vec<PromptProposalDiagnostic> {
    rows.iter()
        .filter(|row| row.visual_task.chars().any(char::is_alphanumeric))
        .filter_map(|row| {
            let task = row.visual_task.as_str();
            let start = prompt.match_indices(task).map(|(start, _)| start).find(|start| {
                prose
                    .get(*start..*start + task.len())
                    .is_none_or(|text| !text.trim().is_empty())
            })?;
            let severity = if is_short_visual_task(task) {
                "warning"
            } else {
                "error"
            };
            Some(prompt_rule_diagnostic(
                "app.prompt_help_visual_task",
                severity,
                format!(
                    "\"{task}\" is the director's viewing task from the storyboard and must not appear in the prompt."
                ),
                "the visible pose, action or framing that achieves the viewing task",
                Some(start..start + task.len()),
            ))
        })
        .collect()
}

fn check_prompt_rules(
    prompt: &str,
    rules: &PromptRules,
    compiled: Option<&CompiledPromptFacts>,
) -> Vec<PromptProposalDiagnostic> {
    let prose = unquoted_prose(prompt);
    let mut diagnostics = native_marker_ranges(prompt, rules)
        .into_iter()
        .map(|range| {
            let marker = prompt.get(range.clone()).unwrap_or_default();
            prompt_rule_diagnostic(
                "app.prompt_help_native_marker",
                "error",
                format!(
                    "Do not write the model marker {marker} by hand; Openflow adds it when it compiles a reference."
                ),
                "an @{...} reference",
                Some(range),
            )
        })
        .collect::<Vec<_>>();
    if rules.minimax_h3 {
        diagnostics.extend(frame_sentence_diagnostic(prompt, rules));
    }
    if rules.english_body {
        diagnostics.extend(english_body_diagnostic(prompt, &prose, compiled));
    }
    if rules.minimax_format {
        diagnostics.extend(key_order_diagnostic(prompt, rules, compiled));
    }
    if rules.video
        && rules.syntax == PromptSlotSyntax::semantic_omit()
        && let Some(compiled) = compiled
    {
        diagnostics.extend(reference_order_diagnostics(&prose, compiled));
    }
    diagnostics.extend(visual_task_diagnostics(
        prompt,
        &prose,
        &rules.storyboard_rows,
    ));
    diagnostics
}

fn direct_character_name_diagnostic(
    written: &str,
    range: Option<Range<usize>>,
) -> PromptProposalDiagnostic {
    prompt_rule_diagnostic(
        DiagnosticCode::PROMPT_CHARACTER_NAME.as_str(),
        "error",
        format!(
            "`{written}` puts a character name in the prompt outside dialogue. Replace it with the character's @{{id#image}} reference and a visual role, such as \"the man in the grey coat\"; if the character has no entity, write only the visual role."
        ),
        "an @{id#image} reference with a visual role",
        range,
    )
}

fn compile_diagnostic(
    diagnostic: &Diagnostic,
    prompt: &str,
    blocks_character_names: bool,
) -> PromptProposalDiagnostic {
    if diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME {
        return proposal_diagnostic_from(diagnostic);
    }
    let range = (!diagnostic.range().is_empty()).then(|| diagnostic.range().clone());
    let name = diagnostic.value().unwrap_or_default();
    match diagnostic.field() {
        Some(address) => {
            let file = diagnostic
                .related()
                .first()
                .and_then(|location| location.path())
                .map(|path| format!(" in `{path}`"))
                .unwrap_or_default();
            PromptProposalDiagnostic::new(
                diagnostic.code().as_str(),
                "warning",
                format!(
                    "The character name `{name}` comes from entity `{address}`{file}, not from the proposed prompt. Do not rewrite the prompt for it; tell the user to describe the look without that name in the description in that entity file."
                ),
                Some(address.to_owned()),
                diagnostic.expected().map(str::to_owned),
                range,
            )
        }
        None if blocks_character_names && !is_quoted(prompt, diagnostic.range().clone()) => {
            let written = range
                .clone()
                .and_then(|range| prompt.get(range))
                .unwrap_or(name);
            direct_character_name_diagnostic(written, range)
        }
        None => proposal_diagnostic_from(diagnostic),
    }
}

fn lint_finding_range(prompt: &str, finding: &CreativeLintFinding) -> Option<Range<usize>> {
    let subject = finding.subject.as_deref()?;
    let prose = unquoted_prose(prompt);
    let is_word = |character: Option<char>| {
        character.is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
    };
    let is_whole = |range: &Range<usize>| {
        let before = prose.get(..range.start).unwrap_or_default();
        let after = prose.get(range.end..).unwrap_or_default();
        !(is_word(subject.chars().next()) && is_word(before.chars().next_back()))
            && !(is_word(subject.chars().next_back()) && is_word(after.chars().next()))
    };
    let whole = 0..prompt.len();
    let name_references = scan_references(prompt, std::slice::from_ref(&whole))
        .filter(|reference| {
            reference.text() == subject
                && parse_target(reference.text())
                    .is_ok_and(|target| target.selector() == Some(SelectorValue::Name))
        })
        .map(|reference| reference.span());
    prose
        .match_indices(subject)
        .map(|(start, found)| start..start + found.len())
        .filter(is_whole)
        .chain(name_references)
        .find(|range| {
            let before = prompt.get(..range.start).unwrap_or_default();
            before.matches('\n').count() + 1 == finding.line
        })
}

fn push_lint_finding(
    validation: &mut PromptValidation,
    prompt: &str,
    finding: &CreativeLintFinding,
) {
    let range = lint_finding_range(prompt, finding);
    if finding.code != DiagnosticCode::PROMPT_CHARACTER_NAME.as_str() {
        validation.push(PromptProposalDiagnostic::new(
            finding.code.as_str(),
            finding.severity.as_str(),
            finding.message.as_str(),
            Some("prompt".to_owned()),
            None,
            range,
        ));
        return;
    }
    let subject = finding.subject.as_deref().unwrap_or_default();
    let (reported, diagnostic) = match range {
        Some(range) => (
            &validation.blocking,
            direct_character_name_diagnostic(subject, Some(range)),
        ),
        None => (
            &validation.warnings,
            PromptProposalDiagnostic::new(
                finding.code.as_str(),
                "warning",
                finding.message.as_str(),
                None,
                None,
                None,
            ),
        ),
    };
    let quoted = format!("`{subject}`");
    let is_reported = reported.iter().any(|existing| {
        existing.code() == finding.code
            && existing.field().is_some()
            && existing.message().contains(&quoted)
    });
    if !is_reported {
        validation.push(diagnostic);
    }
}

fn lint_proposed_prompt(
    validation: &mut PromptValidation,
    prompt: &str,
    kind: GenerationKind,
    snapshot: &project_model::SemanticSnapshot,
) {
    let scripts = project_scripts(snapshot)
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>();
    let tag = kind.tag_name();
    let source = format!("<{tag}><prompt>{}</prompt></{tag}>", escape_text(prompt));
    let report = lint_prompt_with_scripts(
        &source,
        Some(snapshot),
        &scripts,
        &PromptLintOptions::default(),
    );
    for finding in &report.findings {
        push_lint_finding(validation, prompt, finding);
    }
}

pub(crate) async fn validate_proposed_prompt(
    handle: &AppHandle,
    session: &SessionHandle,
    node: &SymbolId,
    prompt: &str,
) -> Result<PromptValidation, AppError> {
    let mut blocking = Vec::new();
    validate_target(handle, Some(session), node, &mut blocking)?;
    if !blocking.is_empty() {
        return Ok(PromptValidation {
            blocking,
            warnings: Vec::new(),
        });
    }
    if prompt.chars().count() > MAX_PROMPT_CHARACTERS {
        blocking.push(PromptProposalDiagnostic::new(
            "project_model.limit_exceeded",
            "error",
            format!("field prompt: expected at most {MAX_PROMPT_CHARACTERS} characters"),
            Some("prompt".to_owned()),
            Some(format!("at most {MAX_PROMPT_CHARACTERS} characters")),
            None,
        ));
    }
    let snapshot = handle.semantic_snapshot()?;
    let Some(node_key) = prompt_help_node_key(snapshot.core(), node) else {
        return Err(app_error("app.prompt_help_target_missing"));
    };
    let documents_allowed = prompt_help_row(snapshot.core(), node)
        .is_some_and(|row| row.generation_kind() == Some(GenerationKind::Text));
    if let Err(diagnostics) = validate_generation_prompt_edit(snapshot.core(), &node_key, prompt) {
        for diagnostic in diagnostics {
            push_unique_diagnostic(&mut blocking, proposal_diagnostic_from(&diagnostic));
        }
    }
    let range = 0..prompt.len();
    for reference in scan_references(prompt, std::slice::from_ref(&range)) {
        if let Some(error) = reference.error() {
            push_unique_diagnostic(
                &mut blocking,
                PromptProposalDiagnostic::new(
                    error.code().code(),
                    "error",
                    format!("invalid reference {}", reference.text()),
                    None,
                    None,
                    Some(reference.span()),
                ),
            );
            continue;
        }
        let Ok(target) = parse_target(reference.text()) else {
            continue;
        };
        match project_model::resolve_in_scope(snapshot.core(), node_key.scope(), &target) {
            Ok(resolved) => {
                if !documents_allowed
                    && matches!(
                        resolved.category(),
                        SymbolCategory::Document | SymbolCategory::Section
                    )
                {
                    push_unique_diagnostic(
                        &mut blocking,
                        PromptProposalDiagnostic::new(
                            "project_model.ref.context_forbidden",
                            "error",
                            "field prompt: documents and sections are only allowed in text generation node prompts",
                            Some("prompt".to_owned()),
                            Some("a prompt that writes the needed content directly".to_owned()),
                            Some(reference.span()),
                        ),
                    );
                }
            }
            Err(diagnostic) => {
                let converted = PromptProposalDiagnostic::new(
                    diagnostic.code().as_str(),
                    diagnostic.severity().as_str(),
                    diagnostic_message(&diagnostic),
                    diagnostic.field().map(str::to_owned),
                    diagnostic.expected().map(str::to_owned),
                    Some(reference.span()),
                );
                push_unique_diagnostic(&mut blocking, converted);
            }
        }
    }
    let schema = handle.semantic_node_schema_in_runtime(&node_key).await;
    let row = prompt_help_row(snapshot.core(), node);
    let rules = row.and_then(|row| collect_prompt_rules(&snapshot, row, schema.as_ref()));
    let compile_result = handle
        .preview_compilation_for_prompt_inner(node_key, prompt.to_owned(), CancellationToken::new())
        .await;
    let mut validation = PromptValidation {
        blocking,
        warnings: Vec::new(),
    };
    let mut compiled = None;
    match compile_result {
        Ok(CompileResult::Invalid(diagnostics)) => {
            for diagnostic in &diagnostics {
                validation.push(compile_diagnostic(diagnostic, prompt, rules.is_some()));
            }
        }
        Ok(CompileResult::Pending(requests)) => {
            validation.push(PromptProposalDiagnostic::new(
                "project_model.media_facts_pending",
                "warning",
                format!("media facts are pending for {} input(s)", requests.len()),
                None,
                None,
                None,
            ));
        }
        Ok(CompileResult::Ready(plan)) => {
            for diagnostic in plan.diagnostics() {
                validation.push(compile_diagnostic(diagnostic, prompt, rules.is_some()));
            }
            if schema.is_some() {
                compiled = Some(CompiledPromptFacts::from_plan(&plan));
            }
        }
        Ok(_) => {}
        Err(error) if error.code().as_str() == "app.cancelled" => return Err(error),
        Err(error) => validation.push(PromptProposalDiagnostic::new(
            error.code().as_str(),
            "warning",
            "prompt compilation preview is unavailable",
            None,
            None,
            None,
        )),
    }
    if let Some(rules) = &rules {
        for diagnostic in check_prompt_rules(prompt, rules, compiled.as_ref()) {
            validation.push(diagnostic);
        }
        if let Some(kind) = row.and_then(SymbolRow::generation_kind) {
            lint_proposed_prompt(&mut validation, prompt, kind, snapshot.core());
        }
    }
    Ok(validation)
}

fn ensure_prompt_help_node(
    handle: &AppHandle,
    node: &SymbolId,
    reject_locked: bool,
) -> Result<(), AppError> {
    let snapshot = handle.semantic_snapshot()?;
    let Some(row) = prompt_help_row(snapshot.core(), node) else {
        return Err(app_error("app.prompt_help_target_missing"));
    };
    if row.category() != SymbolCategory::GenerationNode {
        return Err(app_error("app.prompt_help_target_missing"));
    }
    if reject_locked && row.generation_locked() {
        return Err(app_error("app.prompt_help_target_locked"));
    }
    Ok(())
}

fn validate_target(
    handle: &AppHandle,
    session: Option<&SessionHandle>,
    node: &SymbolId,
    blocking: &mut Vec<PromptProposalDiagnostic>,
) -> Result<(), AppError> {
    if let Some(session) = session
        && session.file().prompt_help_node() != Some(node.as_str())
    {
        blocking.push(PromptProposalDiagnostic::new(
            "app.prompt_help_target_missing",
            "error",
            "The target generation node is missing or does not match this session.",
            Some("node".to_owned()),
            Some("the session generation node".to_owned()),
            None,
        ));
        return Ok(());
    }
    let snapshot = handle.semantic_snapshot()?;
    let Some(row) = prompt_help_row(snapshot.core(), node) else {
        blocking.push(PromptProposalDiagnostic::new(
            "app.prompt_help_target_missing",
            "error",
            "The target generation node is missing.",
            Some("node".to_owned()),
            Some("a generation node".to_owned()),
            None,
        ));
        return Ok(());
    };
    if row.category() != SymbolCategory::GenerationNode {
        blocking.push(PromptProposalDiagnostic::new(
            "app.prompt_help_target_missing",
            "error",
            "The target symbol is not a generation node.",
            Some("node".to_owned()),
            Some("a generation node".to_owned()),
            None,
        ));
        return Ok(());
    }
    if row.generation_locked() {
        blocking.push(PromptProposalDiagnostic::new(
            "app.prompt_help_target_locked",
            "error",
            "The target generation node is locked.",
            Some("locked".to_owned()),
            Some("an unlocked generation node".to_owned()),
            None,
        ));
    }
    Ok(())
}

async fn remove_workspace_file(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<(), AppError> {
    let target = workspace.prepare_deletion(path, false).await?;
    workspace.remove(target.confirmed_by_user()).await?;
    Ok(())
}

fn session_header_id(bytes: &[u8]) -> Option<String> {
    let end = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(bytes.len());
    let line = std::str::from_utf8(&bytes[..end]).ok()?;
    let header: Value = serde_json::from_str(line).ok()?;
    let id = header.get("id").and_then(Value::as_str)?;
    types::SessionId::parse(id).ok()?;
    Some(id.to_owned())
}

impl AppHandle {
    pub fn preview_compilation_for_prompt(
        &self,
        node: project_model::NodeKey,
        prompt: String,
    ) -> Result<crate::TaskHandle<CompileResult>, AppError> {
        crate::semantic_run::spawn_preview_compilation_for_prompt(self, node, prompt)
    }

    pub async fn open_prompt_help_session(
        &self,
        node: SymbolId,
    ) -> Result<SessionHandle, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (project_id, _, workspace_id, _) = manager.ensure_current_project()?;
            let snapshot = handle.semantic_snapshot()?;
            let Some(row) = prompt_help_row(snapshot.core(), &node) else {
                return Err(app_error("app.prompt_help_target_missing"));
            };
            if row.category() != SymbolCategory::GenerationNode {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            if row.generation_locked() {
                return Err(app_error("app.prompt_help_target_locked"));
            }
            let file = SessionFile::prompt_help(node.as_str())
                .map_err(|_| app_error("app.prompt_help_target_missing"))?;
            let sessions = manager
                .runtime()
                .list_sessions(&workspace_id)
                .await
                .map_err(AppError::from)?;
            let session = if sessions
                .iter()
                .any(|summary| summary.file.as_str() == file.as_str())
            {
                manager
                    .runtime()
                    .open_session(workspace_id, Some(file))
                    .await
                    .map_err(AppError::from)?
            } else {
                manager
                    .runtime()
                    .create_session_with_file(workspace_id, file)
                    .await
                    .map_err(AppError::from)?
            };
            manager.track_session(project_id, &session);
            Ok(session)
        })
        .await
    }

    pub async fn newer_source_shot(&self, node: NodeKey) -> Result<Option<String>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            let snapshot = semantic.snapshot();
            let core = snapshot.core();
            let Some(row) = core
                .row_in_scope(node.scope(), node.id().as_str())
                .filter(|row| {
                    row.generation_kind() == Some(GenerationKind::Video)
                        && !row.generation_locked()
                        && row
                            .generation_prompt()
                            .is_some_and(|prompt| !prompt.trim().is_empty())
                })
            else {
                return Ok(None);
            };
            let mut seen = BTreeSet::from([node.id()]);
            for root in core
                .file_reference_targets(row.file())
                .filter_map(Target::root)
            {
                if !seen.insert(root) {
                    continue;
                }
                let Some(source) = core
                    .resolve_row_in_scope(node.scope(), root.as_str())
                    .filter(|source| {
                        source.generation_kind() == Some(GenerationKind::Video)
                            && source.generation_params().and_then(|params| params.model())
                                != Some(TITLE_CARD_MODEL_ID)
                    })
                else {
                    continue;
                };
                if clip_is_newer_than_prompt(&workspace, source, row).await? {
                    return Ok(Some(source.display_name().to_owned()));
                }
            }
            Ok(None)
        })
        .await
    }

    pub async fn prompt_help_proposals(
        &self,
        session: &SessionHandle,
        node: &SymbolId,
    ) -> Result<Vec<PromptProposal>, AppError> {
        let handle = self.clone();
        let session = session.clone();
        let node = node.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            if session.file().prompt_help_node() != Some(node.as_str()) {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            ensure_prompt_help_node(&handle, &node, false)?;
            let (snapshot, _) = manager
                .runtime()
                .subscribe(&session)
                .await
                .map_err(AppError::from)?;
            Ok(Self::prompt_proposals_from_snapshot(&snapshot, &node))
        })
        .await
    }

    pub async fn accept_prompt_help_proposal(
        &self,
        session: &SessionHandle,
        node: SymbolId,
        call_id: String,
        live_prompt: String,
    ) -> Result<SessionSnapshot, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            if session.file().prompt_help_node() != Some(node.as_str()) {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            ensure_prompt_help_node(&handle, &node, true)?;
            let (snapshot, _) = manager
                .runtime()
                .subscribe(&session)
                .await
                .map_err(AppError::from)?;
            let proposals = Self::prompt_proposals_from_snapshot(&snapshot, &node);
            let Some(proposal) = proposals
                .iter()
                .find(|proposal| proposal.call_id() == call_id.as_str())
            else {
                return Err(app_error("app.prompt_help_proposal_invalid"));
            };
            if proposal.node() != &node {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            match proposal.status() {
                PromptProposalStatus::Accepted => return Ok(snapshot),
                PromptProposalStatus::Discarded => {
                    return Err(app_error("app.prompt_help_proposal_decided"));
                }
                PromptProposalStatus::Invalid
                | PromptProposalStatus::Pending
                | PromptProposalStatus::Superseded => {
                    return Err(app_error("app.prompt_help_proposal_invalid"));
                }
                PromptProposalStatus::Valid => {}
            }
            if snapshot.running {
                return Err(app_error("app.prompt_help_session_running"));
            }
            let mut blocking = Vec::new();
            validate_target(&handle, Some(&session), &node, &mut blocking)?;
            if !blocking.is_empty() {
                if blocking
                    .iter()
                    .any(|diagnostic| diagnostic.code() == "app.prompt_help_target_locked")
                {
                    return Err(app_error("app.prompt_help_target_locked"));
                }
                return Err(app_error("app.prompt_help_target_missing"));
            }
            if live_prompt.as_str() != proposal.base_prompt() {
                return Err(app_error("app.prompt_help_stale"));
            }
            let proposed_prompt = proposal.proposed_prompt().to_owned();
            let validation =
                validate_proposed_prompt(&handle, &session, &node, &proposed_prompt).await?;
            if !validation.blocking.is_empty() {
                return Err(app_error("app.prompt_help_proposal_invalid"));
            }
            let semantic_snapshot = handle.semantic_snapshot()?;
            let Some(row) = prompt_help_row(semantic_snapshot.core(), &node) else {
                return Err(app_error("app.prompt_help_target_missing"));
            };
            let saved_prompt = row.generation_prompt().unwrap_or_default().to_owned();
            if saved_prompt != proposed_prompt {
                let source = semantic_snapshot.text(row.file()).unwrap_or_default();
                let expected_revision = workspace::FileRevision::from_bytes(source.as_bytes());
                let node_key = project_model::NodeKey::new(row.scope().clone(), node.clone());
                update_semantic_generation_recipe_in_runtime(
                    &handle,
                    node_key,
                    SemanticGenerationRecipeEdit::new().with_prompt(proposed_prompt),
                    expected_revision,
                )
                .await?;
            }
            let outcome = manager
                .runtime()
                .apply(
                    &session,
                    AgentCommand::PromptDecision {
                        call_id,
                        node: node.as_str().to_owned(),
                        decision: PromptDecision::Accepted,
                    },
                )
                .await
                .map_err(AppError::from)?;
            match outcome {
                CommandOutcome::SessionChanged(snapshot) => Ok(snapshot),
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }

    pub async fn discard_prompt_help_proposal(
        &self,
        session: &SessionHandle,
        node: SymbolId,
        call_id: String,
    ) -> Result<SessionSnapshot, AppError> {
        let handle = self.clone();
        let session = session.clone();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            manager.verify_session_project(&session)?;
            if session.file().prompt_help_node() != Some(node.as_str()) {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            ensure_prompt_help_node(&handle, &node, false)?;
            let (snapshot, _) = manager
                .runtime()
                .subscribe(&session)
                .await
                .map_err(AppError::from)?;
            if snapshot.running {
                return Err(app_error("app.prompt_help_session_running"));
            }
            let proposals = Self::prompt_proposals_from_snapshot(&snapshot, &node);
            let Some(proposal) = proposals
                .iter()
                .find(|proposal| proposal.call_id() == call_id.as_str())
            else {
                return Err(app_error("app.prompt_help_proposal_invalid"));
            };
            if proposal.node() != &node {
                return Err(app_error("app.prompt_help_target_missing"));
            }
            if matches!(
                proposal.status(),
                PromptProposalStatus::Accepted | PromptProposalStatus::Discarded
            ) {
                return Err(app_error("app.prompt_help_proposal_decided"));
            }
            let outcome = manager
                .runtime()
                .apply(
                    &session,
                    AgentCommand::PromptDecision {
                        call_id,
                        node: node.as_str().to_owned(),
                        decision: PromptDecision::Discarded,
                    },
                )
                .await
                .map_err(AppError::from)?;
            match outcome {
                CommandOutcome::SessionChanged(snapshot) => Ok(snapshot),
                _ => Err(app_error("agent.run_failed")),
            }
        })
        .await
    }

    pub async fn rename_prompt_help_session(
        &self,
        from: SymbolId,
        to: SymbolId,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .rename_prompt_help_session_in_runtime(&from, &to)
                .await
        })
        .await
    }

    pub(crate) async fn rename_prompt_help_session_in_runtime(
        &self,
        from: &SymbolId,
        to: &SymbolId,
    ) -> Result<(), AppError> {
        if from == to {
            return Ok(());
        }
        let manager = AgentManager::for_handle(self)?;
        let (project_id, _, workspace_id, workspace) = manager.ensure_current_project()?;
        let from_file = SessionFile::prompt_help(from.as_str())
            .map_err(|_| app_error("app.prompt_help_target_missing"))?;
        let to_file = SessionFile::prompt_help(to.as_str())
            .map_err(|_| app_error("app.prompt_help_target_missing"))?;
        let from_path =
            WorkspacePath::parse(&format!(".openflow/sessions/{}", from_file.as_str()))?;
        let to_path = WorkspacePath::parse(&format!(".openflow/sessions/{}", to_file.as_str()))?;
        if workspace.stat(&from_path).await?.is_none() {
            manager
                .close_session_by_file(project_id, &from_file)
                .await?;
            return Ok(());
        }
        let sessions = manager
            .runtime()
            .list_sessions(&workspace_id)
            .await
            .map_err(AppError::from)?;
        let summary = sessions
            .iter()
            .find(|summary| summary.file.as_str() == from_file.as_str());
        if summary.is_some_and(|summary| summary.running) {
            logging::warn!("app.prompt_help_session_rename_skipped_running");
            return Ok(());
        }
        let summary_session_id = summary.map(|summary| summary.session_id.as_str().to_owned());
        manager
            .close_session_by_file(project_id, &from_file)
            .await?;
        let cancel = CancellationToken::new();
        let content = workspace.read(&from_path, &cancel).await?;
        let (bytes, _) = content.into_parts();
        let session_id = session_header_id(&bytes).or(summary_session_id);
        if workspace.stat(&to_path).await?.is_none() {
            match workspace
                .write_with_options(
                    &to_path,
                    &bytes,
                    WriteMode::CreateNew,
                    WriteOptions::default().owner_only(),
                )
                .await
            {
                Ok(_) => {
                    remove_workspace_file(&workspace, &from_path).await?;
                    if let Some(session_id) = &session_id
                        && let Err(error) = agent::plugin_audit::PluginAuditStore::new(
                            self.0.data_directory.clone(),
                        )
                        .update_file_stem(session_id, to_file.as_str())
                    {
                        logging::warn!(
                            kind = ?error.kind(),
                            "app.plugin_audit_file_stem_update_failed"
                        );
                    }
                    logging::info!("app.prompt_help_session_renamed");
                    return Ok(());
                }
                Err(WorkspaceError::AlreadyExists) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let fallback_file = SessionFile::new();
        let fallback_path =
            WorkspacePath::parse(&format!(".openflow/sessions/{}", fallback_file.as_str()))?;
        workspace
            .write_with_options(
                &fallback_path,
                &bytes,
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await?;
        remove_workspace_file(&workspace, &from_path).await?;
        if let Some(session_id) = &session_id
            && let Err(error) =
                agent::plugin_audit::PluginAuditStore::new(self.0.data_directory.clone())
                    .update_file_stem(session_id, fallback_file.as_str())
        {
            logging::warn!(
                kind = ?error.kind(),
                "app.plugin_audit_file_stem_update_failed"
            );
        }
        logging::warn!("app.prompt_help_session_rename_target_exists");
        Ok(())
    }

    pub async fn detach_prompt_help_session(&self, node: SymbolId) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.detach_prompt_help_session_in_runtime(&node).await })
            .await
    }

    pub(crate) async fn detach_prompt_help_session_in_runtime(
        &self,
        node: &SymbolId,
    ) -> Result<(), AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (project_id, _, workspace_id, workspace) = manager.ensure_current_project()?;
        let file = SessionFile::prompt_help(node.as_str())
            .map_err(|_| app_error("app.prompt_help_target_missing"))?;
        let from_path = WorkspacePath::parse(&format!(".openflow/sessions/{}", file.as_str()))?;
        if workspace.stat(&from_path).await?.is_none() {
            return Ok(());
        }
        let sessions = manager
            .runtime()
            .list_sessions(&workspace_id)
            .await
            .map_err(AppError::from)?;
        let summary = sessions
            .iter()
            .find(|summary| summary.file.as_str() == file.as_str());
        if summary.is_some_and(|summary| summary.running) {
            logging::warn!("app.prompt_help_session_detach_skipped_running");
            return Ok(());
        }
        let summary_session_id = summary.map(|summary| summary.session_id.as_str().to_owned());
        manager.close_session_by_file(project_id, &file).await?;
        let cancel = CancellationToken::new();
        let content = workspace.read(&from_path, &cancel).await?;
        let (bytes, _) = content.into_parts();
        let session_id = session_header_id(&bytes).or(summary_session_id);
        let regular_file = SessionFile::new();
        let regular_path =
            WorkspacePath::parse(&format!(".openflow/sessions/{}", regular_file.as_str()))?;
        workspace
            .write_with_options(
                &regular_path,
                &bytes,
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await?;
        remove_workspace_file(&workspace, &from_path).await?;
        if let Some(session_id) = &session_id
            && let Err(error) =
                agent::plugin_audit::PluginAuditStore::new(self.0.data_directory.clone())
                    .update_file_stem(session_id, regular_file.as_str())
        {
            logging::warn!(
                kind = ?error.kind(),
                "app.plugin_audit_file_stem_update_failed"
            );
        }
        logging::info!("app.prompt_help_session_detached");
        Ok(())
    }
}

pub(crate) async fn freeze_prompt_help_context(
    handle: &AppHandle,
    session: &SessionHandle,
    node_id: &str,
    mut message: UserMessage,
    cancel: CancellationToken,
) -> Result<Option<FrozenProjectContext>, AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let Ok(semantic) = handle.semantic_project() else {
        return Ok(None);
    };
    let snapshot = semantic.snapshot();
    let node = match SymbolId::parse(node_id) {
        Ok(node) => node,
        Err(_) => {
            let context_text = unavailable_prompt_help_context(node_id, "missing");
            let frozen = build_frozen_context_from_parts(
                handle,
                &snapshot,
                &message,
                session.session_id().as_str(),
                context_text,
                Vec::new(),
            )
            .await
            .map_err(|_| AgentError::ToolFailed)?;
            return Ok(Some(frozen));
        }
    };
    let row = prompt_help_row(snapshot.core(), &node);
    let unavailable_reason = match row {
        None => Some("missing"),
        Some(row) if row.category() != SymbolCategory::GenerationNode => Some("missing"),
        Some(row) if row.generation_locked() => Some("locked"),
        Some(_) => None,
    };
    if let Some(reason) = unavailable_reason {
        let context_text = unavailable_prompt_help_context(node.as_str(), reason);
        let frozen = build_frozen_context_from_parts(
            handle,
            &snapshot,
            &message,
            session.session_id().as_str(),
            context_text,
            Vec::new(),
        )
        .await
        .map_err(|_| AgentError::ToolFailed)?;
        return Ok(Some(frozen));
    }
    let manager = AgentManager::for_handle(handle).map_err(|_| AgentError::ToolFailed)?;
    let (session_snapshot, _stream) = manager
        .runtime()
        .subscribe(session)
        .await
        .map_err(|_| AgentError::ToolFailed)?;
    let saved_prompt = row
        .and_then(|row| row.generation_prompt())
        .unwrap_or_default()
        .to_owned();
    let turn = PromptHelpTurn::new(node.clone(), saved_prompt.clone(), PromptHelpIntent::Refine);
    let frozen = build_frozen_context(
        handle,
        &node,
        &mut message,
        &turn,
        &snapshot,
        &session_snapshot,
    )
    .await
    .map_err(|_| AgentError::ToolFailed)?;
    Ok(Some(frozen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_assets::find_builtin_skill;
    use agent::{PromptDecision, PromptDecisionView, SessionMessage, ToolCallView};

    fn pack_input() -> PromptHelpPackInput {
        PromptHelpPackInput {
            project_language: "zh-CN".to_owned(),
            node_section: "<node id=\"shot02\" kind=\"image\"><inputs></inputs></node>\n".to_owned(),
            current_prompt: "@{linxiao/elder} in rain".to_owned(),
            compile_preview: CompilePreviewSection {
                status: "ready".to_owned(),
                pending_count: 0,
                diagnostics: vec!["<diagnostic code=\"warning\"/>".to_owned()],
                compiled_text: "林霄 须发花白 in rain".to_owned(),
                slots: vec!["<slot role=\"reference-image\" source=\"media:young.png\" transform=\"whole\" pending=\"false\" required=\"false\"/>".to_owned()],
                unavailable_code: None,
            },
            turn_intent: "write_fully".to_owned(),
            turn_text: "Write it fully".to_owned(),
            turn_references: vec!["linxiao/elder".to_owned()],
            turn_templates: vec!["character/profile".to_owned()],
            skill_name: "image-prompting".to_owned(),
            skill_body: "IMAGE_SKILL_BODY".to_owned(),
            format_rules: None,
            decisions: vec![
                "<decision call_id=\"call-1\" decision=\"accepted\" node=\"shot02\"/>".to_owned(),
            ],
            decision_excerpts: vec![
                "<decision_excerpt call_id=\"call-1\">tightened framing</decision_excerpt>"
                    .to_owned(),
            ],
            references: vec![ReferenceSection {
                address: "linxiao/elder".to_owned(),
                entity_name: "林霄".to_owned(),
                variant_name: "老年".to_owned(),
                bare: false,
                binds_primary_image_slot: false,
                aliases: vec!["Lin Xiao".to_owned()],
                description: Some("须发花白。".to_owned()),
                primary_media: Some("media/imports/elder.png".to_owned()),
                referenced_image_id: Some("elderhash".to_owned()),
                default_address: Some("linxiao/default".to_owned()),
                default_variant_name: Some("少年".to_owned()),
                default_description: Some("黑发微乱，穿青色布衣。".to_owned()),
                default_media: Some("media/imports/young.png".to_owned()),
                default_image_id: Some("younghash".to_owned()),
            }],
            storyboard: None,
            neighbor_shots: vec![NeighborShotSection {
                tag: "previous_shot",
                id: "shot01".to_owned(),
                name: "Rain & \"fog\"".to_owned(),
                model: "video-preview".to_owned(),
                link: ShotLink::Sequence,
                clip_ready: true,
                clip_newer_than_prompt: false,
                frame_name: "last",
                frame: Some(StructuredInputMedia {
                    path: "media/outputs/shot01.mp4".to_owned(),
                    media_type: MediaType::Video,
                    frame: Some(SelectorValue::Last),
                }),
                image_id: None,
                prompt: "He <stops> at the door.".to_owned(),
            }],
            templates: vec![TemplateSection {
                mention_index: 0,
                id: "character/profile".to_owned(),
                kind: "drafting".to_owned(),
                scope: "builtin".to_owned(),
                body: "TEMPLATE_BODY".to_owned(),
            }],
            aspect_ratio: "16:9".to_owned(),
            resolution: "1080p".to_owned(),
            fps: 24,
            language: "zh-CN".to_owned(),
            style_entities: vec![StyleSection {
                address: "ink".to_owned(),
                name: "水墨".to_owned(),
                aliases: vec!["Ink".to_owned()],
                description: Some("淡墨渲染，留白".to_owned()),
                media: Some("media/imports/ink.png".to_owned()),
                image_id: Some("inkhash".to_owned()),
            }],
            schema_details: vec!["<parameter key=\"aspect-ratio\" type=\"text\"/>".to_owned()],
            mentions: vec!["<mention type=\"canvas\" label=\"frame\" data_type=\"IMAGE\"/>".to_owned()],
            image_omissions: vec!["<image_omitted path=\"media/extra.png\" reason=\"cap\"/>".to_owned()],
        }
    }

    #[test]
    fn context_pack_contains_contract_sections() {
        let input = pack_input();
        let built = build_prompt_help_pack(&input);
        let text = built.text;
        assert!(text.starts_with("<prompt_help_context>\n"));
        assert!(text.contains("<project_language>zh-CN</project_language>"));
        assert!(text.contains("<node id=\"shot02\""));
        assert!(text.contains("<current_prompt>@{linxiao/elder} in rain</current_prompt>"));
        assert!(text.contains("<compile_preview status=\"ready\" pending=\"0\">"));
        assert!(text.contains("<compiled_prompt>林霄 须发花白 in rain</compiled_prompt>"));
        assert!(text.contains("<slot role=\"reference-image\""));
        assert!(text.contains("<turn intent=\"write_fully\">"));
        assert!(text.contains("<text>Write it fully</text>"));
        assert!(text.contains("<referenced_addresses>linxiao/elder</referenced_addresses>"));
        assert!(text.contains("<template_ids>character/profile</template_ids>"));
        assert!(text.contains("<skill name=\"image-prompting\" scope=\"builtin\">"));
        assert!(text.contains("IMAGE_SKILL_BODY"));
        assert!(!text.contains("<skill_note>"));
        assert!(
            text.contains("<decision call_id=\"call-1\" decision=\"accepted\" node=\"shot02\"/>")
        );
        assert!(text.contains("<reference address=\"linxiao/elder\""));
        assert!(text.contains("<description>须发花白。</description>"));
        assert!(text.contains(
            "<default_variant_description>黑发微乱，穿青色布衣。</default_variant_description>"
        ));
        assert!(text.contains("<aliases>Lin Xiao</aliases>"));
        assert!(text.contains("image_id=\"elderhash\""));
        assert!(text.contains("image_id=\"younghash\""));
        assert!(text.contains(
            "<neighbor_shots>\n<previous_shot id=\"shot01\" name=\"Rain &amp; &quot;fog&quot;\" model=\"video-preview\" link=\"sequence\" clip=\"ready\" frame=\"last\" lookup=\"view_reference\"><prompt>He &lt;stops&gt; at the door.</prompt></previous_shot>\n</neighbor_shots>\n"
        ));
        assert!(text.contains(
            "<template id=\"character/profile\" kind=\"drafting\" scope=\"builtin\" bytes=\"13\"/>"
        ));
        assert!(!text.contains("TEMPLATE_BODY"));
        assert!(text.contains("<creative_defaults aspect_ratio=\"16:9\" resolution=\"1080p\" fps=\"24\" language=\"zh-CN\"/>"));
        assert!(text.contains("<style_entity address=\"ink\" name=\"水墨\"/>"));
        assert!(text.contains(
            "<style_description address=\"ink\" name=\"水墨\" has_style_image=\"true\">"
        ));
        assert!(text.contains("<description>淡墨渲染，留白</description>"));
        assert!(text.contains("<parameter key=\"aspect-ratio\" type=\"text\"/>"));
        assert!(text.contains("<mention type=\"canvas\" label=\"frame\" data_type=\"IMAGE\"/>"));
        assert!(
            text.contains(
                "<decision_excerpt call_id=\"call-1\">tightened framing</decision_excerpt>"
            )
        );
        assert!(text.contains("<image_omitted path=\"media/extra.png\" reason=\"cap\"/>"));
        assert!(built.templates.len() == 1);
        assert_eq!(built.templates[0].body, "TEMPLATE_BODY");
    }

    #[test]
    fn long_style_defaults_are_previewed_and_missing_style_images_are_marked() {
        let mut style = pack_input().style_entities.remove(0);
        style.media = None;
        style.image_id = None;
        let limit = "墨".repeat(STYLE_DEFAULT_MAX_CHARS);
        style.description = Some(limit.clone());
        let item = render_style_item(&style);
        assert!(item.contains("has_style_image=\"false\">"));
        assert!(item.contains(&format!("<description>{limit}</description>")));

        style.description = Some(format!("{limit}渲染"));
        let item = render_style_item(&style);
        assert!(item.contains("has_style_image=\"false\" long_default=\"true\">"));
        assert!(item.contains(&format!("<description>{limit}...</description>")));
    }

    #[test]
    fn overflow_drops_low_priority_sections_before_descriptions_and_preview() {
        let mut input = pack_input();
        input.current_prompt = "PROTECTED_PROMPT".to_owned();
        input.turn_text = "PROTECTED_TURN".to_owned();
        input.skill_body = "PROTECTED_SKILL".to_owned();
        input.compile_preview.compiled_text = "c".repeat(15_000);
        input.references[0].description = Some("r".repeat(15_000));
        input.references[0].default_description = Some("d".repeat(15_000));
        input.templates[0].body = "t".repeat(15_000);
        input.style_entities[0].aliases = vec!["s".repeat(15_000)];
        input.schema_details = vec![format!("<parameter key=\"{}\"/>", "x".repeat(15_000))];
        input.mentions = vec![format!("<mention label=\"{}\"/>", "m".repeat(15_000))];
        input.decision_excerpts = vec![format!(
            "<decision_excerpt call_id=\"call-1\">{}</decision_excerpt>",
            "e".repeat(15_000)
        )];
        let built = build_prompt_help_pack(&input);
        let text = built.text;
        assert!(text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(text.contains("PROTECTED_PROMPT"));
        assert!(text.contains("PROTECTED_TURN"));
        assert!(text.contains("PROTECTED_SKILL"));
        assert!(text.contains("<compiled_prompt>"));
        assert!(text.contains("<reference address=\"linxiao/elder\""));
        assert!(text.contains("<default_variant_description>"));
        assert!(text.contains("<templates total_bytes=\"15000\">"));
        assert!(text.contains("<style_descriptions>"));
        assert!(text.contains("<previous_shot id=\"shot01\""));
        assert!(text.contains("[truncated]"));
        assert!(!text.contains("<model_schema_details>"));
        assert!(!text.contains("<mentions>"));
        assert!(!text.contains("<decision_excerpts>"));
        assert!(text.contains("<omitted section=\"model_schema_details\""));
        assert!(text.contains("<omitted section=\"mentions\""));
        assert!(text.contains("<omitted section=\"decision_excerpts\""));
        assert_eq!(built.templates.len(), 1);
        assert!(!built.templates[0].truncated);
        assert_eq!(built.templates[0].body.len(), 15_000);
    }

    #[test]
    fn overflow_omits_template_bodies_and_default_descriptions_before_primary_descriptions() {
        let mut input = pack_input();
        input.compile_preview.compiled_text = "c".repeat(25_000);
        input.references[0].description = Some("r".repeat(25_000));
        input.references[0].default_description = Some("d".repeat(25_000));
        input.templates[0].body = "t".repeat(25_000);
        input.style_entities[0].aliases = vec!["s".repeat(25_000)];
        input.schema_details = vec![format!("<parameter key=\"{}\"/>", "x".repeat(25_000))];
        input.mentions = vec![format!("<mention label=\"{}\"/>", "m".repeat(25_000))];
        input.decision_excerpts = vec![format!(
            "<decision_excerpt call_id=\"call-1\">{}</decision_excerpt>",
            "e".repeat(25_000)
        )];
        let built = build_prompt_help_pack(&input);
        let text = built.text;
        assert!(text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(text.contains("<compiled_prompt>"));
        assert!(text.contains("<reference address=\"linxiao/elder\""));
        assert!(text.contains("<description>rrrr"));
        assert!(text.contains("<reference_default_variants>"));
        assert!(text.contains("<default_variant_description>dddd"));
        assert!(text.contains("[truncated]"));
        assert!(!text.contains("<templates total_bytes"));
        assert!(!text.contains("<style_descriptions>"));
        assert!(!text.contains("<model_schema_details>"));
        assert!(!text.contains("<mentions>"));
        assert!(!text.contains("<decision_excerpts>"));
        assert!(text.contains("<omitted template=\"character/profile\" reason=\"budget\"/>"));
        assert_eq!(built.templates.len(), 1);
        assert!(built.templates[0].omitted);
        assert!(built.templates[0].body.is_empty());
    }

    #[test]
    fn overflow_truncates_template_body_and_marks_decision() {
        let mut input = pack_input();
        input.templates[0].body = "t".repeat(70_000);
        let built = build_prompt_help_pack(&input);
        let text = built.text;
        assert!(text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(text.contains("truncated=\"true\""));
        assert!(text.contains("<truncated section=\"templates\"/>"));
        assert!(!text.contains(&"t".repeat(1_000)));
        assert_eq!(built.templates.len(), 1);
        assert!(built.templates[0].truncated);
        assert!(!built.templates[0].omitted);
        assert!(!built.templates[0].body.is_empty());
        assert!(built.templates[0].body.len() < 70_000);
        assert!("t".repeat(70_000).starts_with(&built.templates[0].body));
    }

    #[test]
    fn utf8_descriptions_truncate_on_character_boundaries() {
        let mut input = pack_input();
        input.references[0].description = Some("汉".repeat(70_000));
        let built = build_prompt_help_pack(&input);
        assert!(built.text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(built.text.contains("<reference address=\"linxiao/elder\""));
        assert!(built.text.contains("[truncated]"));
        assert!(built.text.contains("<description>汉汉"));
    }

    #[test]
    fn protected_prompt_is_never_dropped_when_it_exceeds_limit() {
        let mut input = pack_input();
        input.current_prompt = "山".repeat(30_000);
        let built = build_prompt_help_pack(&input);
        assert!(built.text.len() > PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(built.text.contains(&"山".repeat(30_000)));
        assert!(built.text.contains("<node id=\"shot02\""));
        assert!(built.text.contains("<text>Write it fully</text>"));
        assert!(built.text.contains("IMAGE_SKILL_BODY"));
    }

    #[test]
    fn image_candidates_cap_at_twenty_and_keep_priority_order() {
        let mut candidates = Vec::new();
        let mut order = 0usize;
        for index in 0..18 {
            add_image_candidate(
                &mut candidates,
                format!("canvas-{index}.png"),
                None,
                "image/png".to_owned(),
                ImagePriority::MentionCanvas,
                &mut order,
            );
        }
        for priority in [
            ImagePriority::PromptReferenced,
            ImagePriority::MentionEntity,
            ImagePriority::InputSlot,
        ] {
            for index in 0..2 {
                add_image_candidate(
                    &mut candidates,
                    format!("{priority:?}-{index}.png"),
                    None,
                    "image/png".to_owned(),
                    priority,
                    &mut order,
                );
            }
        }
        let (selected, dropped) = select_image_candidates(candidates);
        assert_eq!(selected.len(), PROMPT_HELP_IMAGE_LIMIT);
        assert_eq!(dropped.len(), 4);
        assert!(
            dropped
                .iter()
                .all(|candidate| candidate.priority == ImagePriority::MentionCanvas)
        );
        assert_eq!(dropped[0].source_path, "canvas-17.png");
        assert_eq!(dropped[3].source_path, "canvas-14.png");
        assert!(
            selected
                .iter()
                .any(|candidate| candidate.source_path == "canvas-0.png")
        );
        assert!(
            selected
                .iter()
                .any(|candidate| candidate.source_path == "canvas-13.png")
        );
        assert!(selected.windows(2).all(|pair| {
            (pair[0].priority, pair[0].order) <= (pair[1].priority, pair[1].order)
        }));
        assert_eq!(
            selected.last().map(|candidate| candidate.priority),
            Some(ImagePriority::InputSlot)
        );
    }

    #[test]
    fn image_candidates_deduplicate_by_path_and_mime_keeping_higher_priority() {
        let mut candidates = Vec::new();
        let mut order = 0usize;
        add_image_candidate(
            &mut candidates,
            "shared.png".to_owned(),
            None,
            "image/png".to_owned(),
            ImagePriority::MentionCanvas,
            &mut order,
        );
        add_image_candidate(
            &mut candidates,
            "shared.png".to_owned(),
            None,
            "image/png".to_owned(),
            ImagePriority::InputSlot,
            &mut order,
        );
        add_image_candidate(
            &mut candidates,
            "shared.png".to_owned(),
            None,
            "image/png".to_owned(),
            ImagePriority::PromptReferenced,
            &mut order,
        );
        let (selected, dropped) = select_image_candidates(candidates);
        assert!(dropped.is_empty());
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].priority, ImagePriority::InputSlot);
    }

    #[test]
    fn image_candidates_keep_different_frames_of_one_video() {
        let mut candidates = Vec::new();
        let mut order = 0usize;
        for frame in [
            SelectorValue::Last,
            SelectorValue::First,
            SelectorValue::Last,
        ] {
            let media = StructuredInputMedia {
                path: "media/outputs/shot01.mp4".to_owned(),
                media_type: MediaType::Video,
                frame: Some(frame),
            };
            add_media_candidate(
                &mut candidates,
                &media,
                ImagePriority::NeighborShot,
                &mut order,
            );
        }
        let (selected, dropped) = select_image_candidates(candidates);
        assert!(dropped.is_empty());
        assert_eq!(
            selected
                .iter()
                .map(|candidate| image_key(&candidate.source_path, candidate.frame))
                .collect::<Vec<_>>(),
            vec![
                "media/outputs/shot01.mp4#last",
                "media/outputs/shot01.mp4#first"
            ]
        );
    }

    #[test]
    fn prompt_help_skills_select_video_prompting_only_for_video_nodes() {
        assert_eq!(
            prompt_help_skill_name(GenerationKind::Video),
            "video-prompting"
        );
        for kind in [
            GenerationKind::Image,
            GenerationKind::Audio,
            GenerationKind::Text,
        ] {
            assert_eq!(prompt_help_skill_name(kind), "image-prompting");
        }
    }

    #[test]
    fn structured_inputs_bind_actual_image_id_or_visual_lookup_hints() {
        let mut image_ids = BTreeMap::new();
        image_ids.insert("media/selected.png".to_owned(), "hash-a\"<&".to_owned());
        let selected = StructuredInputSection {
            role: "reference-image".to_owned(),
            target: "hero/default#image".to_owned(),
            name: "Hero".to_owned(),
            media: Some(StructuredInputMedia {
                path: "media/selected.png".to_owned(),
                media_type: MediaType::Image,
                frame: None,
            }),
        };
        let selected_line = render_structured_input_line(&selected, &image_ids);
        assert!(selected_line.contains("target=\"hero/default#image\""));
        assert!(selected_line.contains("image_id=\"hash-a&quot;&lt;&amp;\""));
        assert!(!selected_line.contains("view_reference"));

        let unavailable = StructuredInputSection {
            role: "first-frame".to_owned(),
            target: "shot07#at=50%".to_owned(),
            name: "Shot 07".to_owned(),
            media: Some(StructuredInputMedia {
                path: "media/not-selected.png".to_owned(),
                media_type: MediaType::Image,
                frame: None,
            }),
        };
        let unavailable_line = render_structured_input_line(&unavailable, &image_ids);
        assert!(unavailable_line.contains("lookup=\"view_reference\""));
        assert!(!unavailable_line.contains("image_id"));

        let video = StructuredInputSection {
            role: "reference-video".to_owned(),
            target: "shot07".to_owned(),
            name: "Shot 07".to_owned(),
            media: Some(StructuredInputMedia {
                path: "media/outputs/shot07.mp4".to_owned(),
                media_type: MediaType::Video,
                frame: None,
            }),
        };
        let video_line = render_structured_input_line(&video, &image_ids);
        assert!(video_line.contains("lookup=\"view_reference\""));
        assert!(video_line.contains("frame_selectors=\"#first #last #f=0 #t=2.5s #at=50%\""));

        image_ids.insert(
            "media/outputs/shot07.mp4#last".to_owned(),
            "frame-hash".to_owned(),
        );
        let video_frame = StructuredInputSection {
            role: "first-frame".to_owned(),
            target: "shot07#last".to_owned(),
            name: "Shot 07".to_owned(),
            media: Some(StructuredInputMedia {
                path: "media/outputs/shot07.mp4".to_owned(),
                media_type: MediaType::Video,
                frame: Some(SelectorValue::Last),
            }),
        };
        let video_frame_line = render_structured_input_line(&video_frame, &image_ids);
        assert!(video_frame_line.contains("image_id=\"frame-hash\""));
        assert!(!video_frame_line.contains("view_reference"));

        let audio = StructuredInputSection {
            role: "reference-audio".to_owned(),
            target: "voice/hero".to_owned(),
            name: "Hero Voice".to_owned(),
            media: Some(StructuredInputMedia {
                path: "media/imports/hero.wav".to_owned(),
                media_type: MediaType::Audio,
                frame: None,
            }),
        };
        let audio_line = render_structured_input_line(&audio, &image_ids);
        assert!(!audio_line.contains("lookup=\"view_reference\""));
        assert!(!audio_line.contains("image_id"));
    }

    fn tool_call(
        id: &str,
        arguments: Value,
        status: ToolStatus,
        result: Option<String>,
    ) -> MessagePart {
        MessagePart::Tool {
            id: id.to_owned(),
            call: ToolCallView {
                id: id.to_owned(),
                name: "propose_prompt".to_owned(),
                arguments,
                status,
                result,
                question: None,
            },
        }
    }

    fn session_message(role: SessionMessageRole, parts: Vec<MessagePart>) -> SessionMessage {
        SessionMessage {
            id: format!("msg-{role:?}"),
            entry_id: format!("entry-{role:?}"),
            role,
            content: String::new(),
            parts,
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        }
    }

    #[test]
    fn proposal_projection_covers_statuses_and_latest_call() {
        let node = SymbolId::parse("shot02").unwrap();
        let valid_result = serde_json::json!({
            "status": "valid",
            "node": "shot02",
            "basePrompt": "base",
            "summary": "tightened",
            "diagnostics": [],
            "warnings": []
        })
        .to_string();
        let invalid_result = serde_json::json!({
            "status": "invalid",
            "node": "shot02",
            "basePrompt": "base",
            "diagnostics": [{
                "code": "project_model.ref.root_missing",
                "severity": "error",
                "message": "field ref: expected an entity",
                "field": "ref",
                "expected": "an entity",
                "range": [2, 6]
            }],
            "warnings": []
        })
        .to_string();
        let older = session_message(
            SessionMessageRole::Assistant,
            vec![tool_call(
                "call-old",
                serde_json::json!({"prompt": "old proposal", "summary": "old"}),
                ToolStatus::Success,
                Some(valid_result.clone()),
            )],
        );
        let latest = session_message(
            SessionMessageRole::Assistant,
            vec![
                tool_call(
                    "call-invalid",
                    serde_json::json!({"prompt": "bad proposal"}),
                    ToolStatus::Error,
                    Some(invalid_result),
                ),
                tool_call(
                    "call-valid",
                    serde_json::json!({"prompt": "new proposal", "summary": "new"}),
                    ToolStatus::Success,
                    Some(valid_result),
                ),
                tool_call(
                    "call-pending",
                    serde_json::json!({"prompt": "pending proposal"}),
                    ToolStatus::Running,
                    None,
                ),
            ],
        );
        let user = session_message(SessionMessageRole::User, Vec::new());
        let messages = vec![older, latest, user];
        let proposals = prompt_proposals_from_messages(&messages, &[], &node);
        assert_eq!(proposals.len(), 4);
        assert_eq!(proposals[0].status(), PromptProposalStatus::Superseded);
        assert_eq!(proposals[1].status(), PromptProposalStatus::Superseded);
        assert_eq!(proposals[2].status(), PromptProposalStatus::Superseded);
        assert_eq!(proposals[3].status(), PromptProposalStatus::Superseded);

        let decisions = vec![
            PromptDecisionView {
                call_id: "call-old".to_owned(),
                node: "shot02".to_owned(),
                decision: PromptDecision::Accepted,
            },
            PromptDecisionView {
                call_id: "call-valid".to_owned(),
                node: "shot02".to_owned(),
                decision: PromptDecision::Discarded,
            },
        ];
        let proposals = prompt_proposals_from_messages(&messages, &decisions, &node);
        assert_eq!(proposals[0].status(), PromptProposalStatus::Accepted);
        assert_eq!(proposals[1].status(), PromptProposalStatus::Superseded);
        assert_eq!(proposals[2].status(), PromptProposalStatus::Discarded);
        assert_eq!(proposals[2].base_prompt(), "base");
        assert_eq!(proposals[2].proposed_prompt(), "new proposal");
        assert_eq!(proposals[2].summary(), Some("new"));
        assert_eq!(proposals[3].status(), PromptProposalStatus::Superseded);
    }

    #[test]
    fn proposal_projection_parses_invalid_diagnostics_and_pending_calls() {
        let node = SymbolId::parse("shot02").unwrap();
        let invalid_result = serde_json::json!({
            "status": "invalid",
            "node": "shot02",
            "basePrompt": "base",
            "diagnostics": [{
                "code": "project_model.ref.root_missing",
                "severity": "error",
                "message": "field ref: expected an entity",
                "field": "ref",
                "expected": "an entity",
                "range": [2, 6]
            }],
            "warnings": []
        })
        .to_string();
        let assistant = session_message(
            SessionMessageRole::Assistant,
            vec![tool_call(
                "call-invalid",
                serde_json::json!({"prompt": "bad"}),
                ToolStatus::Error,
                Some(invalid_result),
            )],
        );
        let proposals = prompt_proposals_from_messages(&[assistant], &[], &node);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].status(), PromptProposalStatus::Invalid);
        let diagnostic = &proposals[0].diagnostics()[0];
        assert_eq!(diagnostic.code(), "project_model.ref.root_missing");
        assert_eq!(diagnostic.severity(), "error");
        assert_eq!(diagnostic.field(), Some("ref"));
        assert_eq!(diagnostic.expected(), Some("an entity"));
        assert_eq!(diagnostic.range(), Some(&(2..6)));

        let pending_assistant = session_message(
            SessionMessageRole::Assistant,
            vec![tool_call(
                "call-pending",
                serde_json::json!({"prompt": "pending"}),
                ToolStatus::Running,
                None,
            )],
        );
        let proposals = prompt_proposals_from_messages(&[pending_assistant], &[], &node);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].status(), PromptProposalStatus::Pending);

        let broken_assistant = session_message(
            SessionMessageRole::Assistant,
            vec![tool_call(
                "call-broken",
                serde_json::json!({"prompt": "broken"}),
                ToolStatus::Error,
                Some("not json".to_owned()),
            )],
        );
        let proposals = prompt_proposals_from_messages(&[broken_assistant], &[], &node);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].status(), PromptProposalStatus::Invalid);
        assert!(!proposals[0].diagnostics().is_empty());
    }

    #[test]
    fn compile_preview_trims_compiled_text_before_slots() {
        let mut input = pack_input();
        input.compile_preview.compiled_text = "c".repeat(70_000);
        input.compile_preview.slots = vec![
            "<slot role=\"reference-image\" source=\"media/a.png\" transform=\"whole\" pending=\"false\" required=\"false\"/>".to_owned(),
            "<slot role=\"style-reference\" source=\"media/b.png\" transform=\"whole\" pending=\"false\" required=\"false\"/>".to_owned(),
        ];
        let built = build_prompt_help_pack(&input);
        assert!(built.text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(built.text.contains("<compiled_prompt>"));
        assert!(built.text.contains("[truncated]"));
        assert!(built.text.contains("role=\"reference-image\""));
        assert!(built.text.contains("role=\"style-reference\""));
        assert!(
            built
                .text
                .contains("<truncated section=\"compile_preview_text\"/>")
        );
    }

    #[test]
    fn compile_preview_trims_slot_tail_when_slots_exceed_budget() {
        let mut input = pack_input();
        input.compile_preview.compiled_text = "c".repeat(70_000);
        input.compile_preview.slots = (0..12)
            .map(|index| format!(
                "<slot role=\"reference-image\" source=\"media/{index:02}.png\" payload=\"{}\"/>",
                "s".repeat(8_000)
            ))
            .collect();
        let built = build_prompt_help_pack(&input);
        assert!(built.text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(!built.text.contains("<compiled_prompt>"));
        assert!(built.text.contains("<slots>"));
        assert!(built.text.contains("<omitted slot=") || built.text.contains("[truncated]"));
        assert!(built.text.contains("media/00.png"));
    }

    #[test]
    fn video_nodes_receive_the_format_rules_of_their_model() {
        let section = |family: &str, model: &str, provider: &str| {
            format_rules_section(GenerationKind::Video, family, model, provider)
                .expect("format rules")
        };
        let minimax = section("minimax-h3", "MiniMax-H3", "studio");
        assert_eq!(minimax.reference, MINIMAX_H3_FORMAT);
        assert!(minimax.body.len() <= 10_240);
        assert!(minimax.body.contains("## 7. From the storyboard row"));
        assert!(!minimax.body.contains("## 8. Capacity"));
        let omni = section("", "gemini-omni-1.2-flash", "google");
        assert_eq!(omni.reference, GEMINI_OMNI_FORMAT);
        assert_eq!(
            omni.body,
            include_str!(
                "../../../resources/skills/workflow/references/methods/formatRules/geminiOmni.md"
            )
        );
        assert_eq!(
            section("", "video-preview", "studio").reference,
            "references/methods/formatRules/generic.md"
        );
        assert!(
            format_rules_section(
                GenerationKind::Video,
                "",
                TITLE_CARD_MODEL_ID,
                "openflow-local"
            )
            .is_none()
        );
        for kind in [
            GenerationKind::Image,
            GenerationKind::Audio,
            GenerationKind::Text,
        ] {
            assert!(format_rules_section(kind, "minimax-h3", "MiniMax-H3", "studio").is_none());
        }
    }

    #[test]
    fn format_rules_survive_budget_pressure_as_a_protected_section() {
        for model in ["MiniMax-H3", "Seedance-2.0"] {
            let mut input = pack_input();
            input.skill_body = find_builtin_skill("video-prompting")
                .expect("video prompting skill")
                .content
                .to_owned();
            input.format_rules = format_rules_section(GenerationKind::Video, "", model, "studio");
            let rules = input.format_rules.expect("format rules");
            let section = format!(
                "</skill>\n<format_rules reference=\"{}\" scope=\"builtin\">\n{}\n</format_rules>\n",
                rules.reference,
                escape_text(rules.body)
            );
            input.references[0].description = Some("r".repeat(20_000));
            let text = build_prompt_help_pack(&input).text;
            assert!(text.contains(&section), "{model}");
            assert!(!text.contains("<omitted_sections>"), "{model}");
            input.references[0].description = Some("r".repeat(70_000));
            input.templates[0].body = "t".repeat(70_000);
            let text = build_prompt_help_pack(&input).text;
            assert!(text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT, "{model}");
            assert!(text.contains("[truncated]"), "{model}");
            assert!(text.contains(&section), "{model}");
        }
    }

    fn storyboard_row(visual_task: &str) -> StoryboardRow {
        let markdown = format!(
            "| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n|---|---|---|---|---|---|---|---|---|---|---|\n| S02 | shot02 / 首帧 | 3s | 切镜头 | {visual_task} | 中景 | 她坐着 | 她 <抬头> | 她看向右侧 | 雨声 | @{{linxiao}} |\n"
        );
        storyboard_clip_rows(&markdown, &SymbolId::parse("shot02").expect("node"))
            .pop()
            .expect("storyboard row")
    }

    #[test]
    fn storyboard_rows_carry_the_visual_task_as_an_attribute_and_yield_to_the_budget() {
        let mut input = pack_input();
        input.storyboard = Some(StoryboardSection {
            document: "ep01".to_owned(),
            rows: vec![storyboard_row("看懂她在等人")],
        });
        assert!(build_prompt_help_pack(&input).text.contains(
            "<storyboard_rows doc=\"ep01\">\n<storyboard_row shot=\"S02\" input_mode=\"首帧\" duration=\"3s\" join=\"切镜头\" visual_task=\"看懂她在等人\"><camera>中景</camera><opening_state>她坐着</opening_state><action>她 &lt;抬头&gt;</action><ending_state>她看向右侧</ending_state><dialogue_sound>雨声</dialogue_sound><assets>@{linxiao}</assets></storyboard_row>\n</storyboard_rows>\n<neighbor_shots>"
        ));
        input.references[0].description = Some("r".repeat(70_000));
        let text = build_prompt_help_pack(&input).text;
        assert!(text.len() <= PROMPT_HELP_CONTEXT_BYTE_LIMIT);
        assert!(!text.contains("<storyboard_rows"));
        assert!(text.contains("<omitted section=\"storyboard_rows\" reason=\"budget\"/>"));
    }

    fn prompt_rules(model: &str, first_frame: bool, last_frame: bool) -> PromptRules {
        let format = video_format_reference_for_model("", model, "studio");
        let minimax_h3 = is_minimax_h3(format, "", model);
        PromptRules {
            syntax: ModelParameterSchema::new("studio", model, "", providers::MediaType::Video)
                .effective_prompt_slot_syntax(),
            minimax_format: format == MINIMAX_H3_FORMAT,
            minimax_h3,
            english_body: minimax_h3 || format == GEMINI_OMNI_FORMAT,
            video: true,
            first_frame,
            last_frame,
            reference_inputs: false,
            storyboard_rows: Vec::new(),
        }
    }

    fn compiled_facts(text: &str, image_roles: &[InputRole]) -> CompiledPromptFacts {
        CompiledPromptFacts {
            text: text.to_owned(),
            image_roles: image_roles.to_vec(),
            has_references: image_roles.iter().any(|role| !is_frame_role(*role)),
        }
    }

    fn found_codes(
        prompt: &str,
        rules: &PromptRules,
        compiled: Option<&CompiledPromptFacts>,
    ) -> Vec<(String, String)> {
        check_prompt_rules(prompt, rules, compiled)
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic
                        .code()
                        .trim_start_matches("app.prompt_help_")
                        .to_owned(),
                    diagnostic.severity().to_owned(),
                )
            })
            .collect()
    }

    fn finding(code: &str, severity: &str) -> (String, String) {
        (code.to_owned(), severity.to_owned())
    }

    fn no_findings() -> Vec<(String, String)> {
        Vec::new()
    }

    const PLAIN_BODY: &str = "integrated_multimodal_description: [Shot 1] Rain.\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A";

    #[test]
    fn hand_written_model_markers_are_blocked_for_every_model() {
        let rules = prompt_rules("video-preview", false, false);
        for marker in [
            "{{ref 1}}",
            "{{ref N}}",
            "<<<image_2>>>",
            "<FIRST_FRAME>",
            "<IMAGE_REF_0>",
            "<Picture 1>",
            "<Video 1>",
            "<audio 12>",
        ] {
            let prompt = format!("雨中，{marker} walks.");
            let diagnostics = check_prompt_rules(&prompt, &rules, None);
            assert_eq!(diagnostics.len(), 1, "{marker}");
            assert_eq!(diagnostics[0].code(), "app.prompt_help_native_marker");
            assert_eq!(diagnostics[0].severity(), "error");
            let range = diagnostics[0].range().expect("marker range").clone();
            assert_eq!(&prompt[range], marker);
        }
        for allowed in [
            "<Subject 1> walks",
            "Picture 1",
            "<Picture frame>",
            "{{ref}}",
        ] {
            assert_eq!(
                found_codes(allowed, &rules, None),
                no_findings(),
                "{allowed}"
            );
        }
    }

    #[test]
    fn bound_frames_allow_their_own_picture_tags_only() {
        let prompt = format!(
            "{FIRST_FRAME_SENTENCE}\n\n{}",
            PLAIN_BODY.replace(
                "[Shot 1] Rain.",
                "[Shot 1] The woman in <Picture 1> stands."
            )
        );
        let rules = prompt_rules("MiniMax-H3", true, false);
        assert_eq!(found_codes(&prompt, &rules, None), no_findings());
        let mut custom_syntax = rules.clone();
        custom_syntax.syntax = PromptSlotSyntax::ref_brace();
        assert_eq!(found_codes(&prompt, &custom_syntax, None), no_findings());
        assert_eq!(
            found_codes(
                &prompt.replace("in <Picture 1>", "in <Picture 2>"),
                &rules,
                None
            ),
            [finding("native_marker", "error")]
        );
        assert_eq!(
            found_codes(
                "The woman in <Picture 1> stands.",
                &prompt_rules("Seedance-2.0", true, false),
                None
            ),
            [finding("native_marker", "error")]
        );
    }

    fn filled_frame_sentence(sentence: &str) -> String {
        sentence.replace("Shot N", "Shot 2").replace("S.SS", "6.00")
    }

    #[test]
    fn frame_sentences_match_the_format_file_and_the_bound_frames() {
        let format = format_rule_for_prompt_help(MINIMAX_H3_FORMAT).expect("format rules");
        for (first_frame, last_frame, sentence) in [
            (true, false, FIRST_FRAME_SENTENCE),
            (true, true, BOTH_FRAMES_SENTENCE),
            (false, true, LAST_FRAME_SENTENCE),
        ] {
            assert!(format.contains(sentence), "{sentence}");
            let sentence = filled_frame_sentence(sentence);
            let rules = prompt_rules("MiniMax-H3", first_frame, last_frame);
            let prompt = format!("{sentence}\n\n{PLAIN_BODY}");
            assert_eq!(
                found_codes(&prompt, &rules, None),
                no_findings(),
                "{sentence}"
            );
            for broken in [
                PLAIN_BODY.to_owned(),
                format!("{sentence}\n{PLAIN_BODY}"),
                format!("Rain.\n\n{prompt}"),
            ] {
                assert_eq!(
                    found_codes(&broken, &rules, None),
                    [finding("frame_line", "error")],
                    "{broken}"
                );
            }
            assert!(
                found_codes(&prompt, &prompt_rules("MiniMax-H3", false, false), None)
                    .contains(&finding("frame_line", "error"))
            );
        }
        for (first_frame, sentence) in [(true, BOTH_FRAMES_SENTENCE), (false, LAST_FRAME_SENTENCE)]
        {
            let rules = prompt_rules("MiniMax-H3", first_frame, true);
            for unfilled in [
                sentence.replace("Shot N", "Shot 2"),
                sentence.replace("S.SS", "6.00"),
            ] {
                let diagnostics =
                    check_prompt_rules(&format!("{unfilled}\n\n{PLAIN_BODY}"), &rules, None);
                assert_eq!(diagnostics.len(), 1, "{unfilled}");
                assert_eq!(diagnostics[0].code(), "app.prompt_help_frame_line");
                assert!(diagnostics[0].message().contains("Replace N"));
            }
        }
        let other_frames = format!(
            "{}\n\n{PLAIN_BODY}",
            filled_frame_sentence(LAST_FRAME_SENTENCE)
        );
        assert_eq!(
            found_codes(&other_frames, &prompt_rules("MiniMax-H3", true, true), None),
            [finding("frame_line", "error")]
        );
        assert_eq!(
            found_codes(PLAIN_BODY, &prompt_rules("hailuo-02", true, false), None),
            no_findings()
        );
    }

    #[test]
    fn english_body_models_accept_chinese_only_in_dialogue_and_quoted_text() {
        let spoken = PLAIN_BODY.replace(
            "[Shot 1] Rain.",
            "[Shot 1] She says, <d>[Chinese] 末班车走了。</d> under a sign reading \"营业中\", “出口”, 「站台」 and 『雨』.",
        );
        let h3 = prompt_rules("MiniMax-H3", false, false);
        let omni = prompt_rules("gemini-omni-1.2-flash", false, false);
        assert_eq!(found_codes(&spoken, &h3, None), no_findings());
        assert_eq!(found_codes(&spoken, &omni, None), no_findings());

        let prompt = format!("{spoken} 她站着 still.");
        for rules in [&h3, &omni] {
            let diagnostics = check_prompt_rules(&prompt, rules, None);
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0].code(), "app.prompt_help_english_body");
            assert_eq!(diagnostics[0].severity(), "error");
            let range = diagnostics[0].range().expect("range").clone();
            assert_eq!(&prompt[range], "她站着");
        }
        for model in ["hailuo-02", "Seedance-2.0", "video-preview"] {
            assert!(
                !found_codes(&prompt, &prompt_rules(model, false, false), None)
                    .contains(&finding("english_body", "error")),
                "{model}"
            );
        }
        assert_eq!(
            found_codes("a 5\" gap\n她站着 \"still\"", &omni, None),
            [finding("english_body", "error")]
        );
        assert_eq!(
            found_codes("A 5\" tall sign reads \"营业中\".", &omni, None),
            no_findings()
        );
    }

    #[test]
    fn chinese_descriptions_expanded_by_a_bare_reference_are_blocked() {
        let omni = prompt_rules("gemini-omni-1.2-flash", false, false);
        let compiled = |text: &str| compiled_facts(text, &[InputRole::ReferenceImage]);
        let bare = compiled(" 黑发微乱，穿青色布衣。 waits.");
        let diagnostics = check_prompt_rules("@{linxiao} waits.", &omni, Some(&bare));
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code(), "app.prompt_help_english_body");
        assert!(diagnostics[0].message().contains("@{entity#image}"));
        assert!(diagnostics[0].range().is_none());
        let quoted = compiled("She says \"林霄\".");
        assert_eq!(
            found_codes("She says \"@{linxiao#name}\".", &omni, Some(&quoted)),
            no_findings()
        );
    }

    #[test]
    fn minimax_keys_that_do_not_match_the_inputs_only_warn() {
        let six = REFERENCE_KEYS
            .map(|key| format!("{key}:\nRain."))
            .join("\n\n");
        let h3 = prompt_rules("MiniMax-H3", false, false);
        let warning = [finding("key_order", "warning")];
        let referenced = compiled_facts("Rain.", &[InputRole::ReferenceImage]);
        let text_only = compiled_facts("Rain.", &[]);
        assert_eq!(found_codes(&six, &h3, Some(&referenced)), no_findings());
        assert_eq!(
            found_codes(PLAIN_BODY, &h3, Some(&text_only)),
            no_findings()
        );
        assert_eq!(found_codes(&six, &h3, Some(&text_only)), warning);
        assert_eq!(found_codes(PLAIN_BODY, &h3, Some(&referenced)), warning);
        let swapped = six
            .replace("summary:", "moved:")
            .replace("retention_analysis:", "summary:")
            .replace("moved:", "retention_analysis:");
        assert_eq!(found_codes(&swapped, &h3, Some(&referenced)), warning);
        let inline = PLAIN_BODY.replace("Rain.", "@{linxiao#image} waits.");
        assert_eq!(found_codes(&inline, &h3, None), warning);
        assert_eq!(
            found_codes("雨。", &prompt_rules("hailuo-02", false, false), None),
            warning
        );
    }

    #[test]
    fn omni_ordinals_warn_when_they_miss_the_delivered_image_order() {
        let omni = prompt_rules("gemini-omni-1.2-flash", false, false);
        let prompt = "The first reference image shows her. The third reference image shows rain.";
        let warning = finding("reference_order", "warning");
        let reference = InputRole::ReferenceImage;
        assert_eq!(
            found_codes(
                prompt,
                &omni,
                Some(&compiled_facts(prompt, &[reference; 3]))
            ),
            no_findings()
        );
        assert_eq!(
            found_codes(
                prompt,
                &omni,
                Some(&compiled_facts(prompt, &[reference; 2]))
            ),
            [warning]
        );
        let with_frames = [InputRole::FirstFrame, InputRole::LastFrame, reference];
        let diagnostics =
            check_prompt_rules(prompt, &omni, Some(&compiled_facts(prompt, &with_frames)));
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message().contains("first-frame"));
        assert_eq!(found_codes(prompt, &omni, None), no_findings());
    }

    #[test]
    fn storyboard_viewing_tasks_must_not_leak_into_the_prompt() {
        let mut rules = prompt_rules("Seedance-2.0", false, false);
        for (task, prompt, expected) in [
            (
                "看懂她在等人",
                "雨夜，看懂她在等人，她抬头。",
                Some("error"),
            ),
            ("看懂她在等人", "雨夜，她抬头。", None),
            ("末班车走了", "她说：“末班车走了。”", None),
            ("等人", "她在等人。", Some("warning")),
            ("She waits", "Rain. She waits by the door.", Some("warning")),
            (
                "We understand she is waiting for him",
                "Rain. We understand she is waiting for him.",
                Some("error"),
            ),
            ("", "她在等人。", None),
            ("—", "雨夜 — 她抬头。", None),
        ] {
            rules.storyboard_rows = vec![storyboard_row(task)];
            assert_eq!(
                found_codes(prompt, &rules, None),
                expected
                    .map(|severity| finding("visual_task", severity))
                    .into_iter()
                    .collect::<Vec<_>>(),
                "{task}: {prompt}"
            );
        }
    }

    fn empty_validation() -> PromptValidation {
        PromptValidation {
            blocking: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn name_diagnostic(range: Range<usize>) -> Diagnostic {
        Diagnostic::new(
            DiagnosticCode::PROMPT_CHARACTER_NAME,
            project_model::Severity::Warning,
            range,
            "rev-1",
        )
        .with_value("林霄")
    }

    fn lint_finding(code: &str, line: usize, subject: &str, message: &str) -> CreativeLintFinding {
        let mut finding = CreativeLintFinding::default();
        finding.code = code.to_owned();
        finding.line = line;
        finding.subject = Some(subject.to_owned());
        finding.message = message.to_owned();
        finding
    }

    #[test]
    fn character_names_written_in_the_prompt_block_the_proposal() {
        let code = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        let prompt = "雨夜，林霄推门。\n林霄回头。";
        let start = prompt.find("林霄").expect("name");
        let range = start..start + "林霄".len();
        let mut validation = empty_validation();
        validation.push(compile_diagnostic(&name_diagnostic(range.clone()), prompt, true));
        push_lint_finding(&mut validation, prompt, &lint_finding(code, 1, "林霄", "name"));
        push_lint_finding(&mut validation, prompt, &lint_finding(code, 2, "林霄", "name"));
        assert!(validation.warnings.is_empty());
        assert_eq!(validation.blocking.len(), 1);
        let diagnostic = &validation.blocking[0];
        assert_eq!(diagnostic.code(), code);
        assert_eq!(diagnostic.severity(), "error");
        assert_eq!(diagnostic.range(), Some(&range));
        assert!(diagnostic.message().contains("`林霄`"));
        assert!(diagnostic.message().contains("@{id#image}"));

        let reference = "@{linxiao#name} opens the door.";
        let mut validation = empty_validation();
        push_lint_finding(
            &mut validation,
            reference,
            &lint_finding(code, 1, "@{linxiao#name}", "name"),
        );
        assert_eq!(validation.blocking.len(), 1);
        assert_eq!(validation.blocking[0].range(), Some(&(0..15)));

        let title_card = compile_diagnostic(&name_diagnostic(range), prompt, false);
        assert_eq!(title_card.severity(), "warning");
    }

    #[test]
    fn character_names_in_tagged_dialogue_do_not_block_the_proposal() {
        let code = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        let prompt = "He says, <d>[Chinese] 林霄，快走。</d>\n林霄 runs.";
        let start = prompt.find("林霄").expect("name");
        let spoken = name_diagnostic(start..start + "林霄".len());
        let mut validation = empty_validation();
        validation.push(compile_diagnostic(&spoken, prompt, true));
        assert!(validation.blocking.is_empty());
        assert_eq!(validation.warnings.len(), 1);

        push_lint_finding(&mut validation, prompt, &lint_finding(code, 2, "林霄", "name"));
        let written = prompt.rfind("林霄").expect("name");
        assert_eq!(validation.blocking.len(), 1);
        assert_eq!(
            validation.blocking[0].range(),
            Some(&(written..written + "林霄".len()))
        );

        let reference = "@{linxiao#name} runs.";
        let direct = compile_diagnostic(&name_diagnostic(0..15), reference, true);
        assert_eq!(direct.severity(), "error");
    }

    #[test]
    fn character_names_from_an_entity_only_warn_and_name_the_source_file() {
        let code = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        let prompt = "@{pier}，她说：“林霄。”";
        let mut validation = empty_validation();
        let diagnostic = name_diagnostic(0..7).with_field("pier/default").with_related(
            project_model::RelatedLocation::in_file("entities/pier.xml", 0..6, "rev-1"),
        );
        validation.push(compile_diagnostic(&diagnostic, prompt, true));
        push_lint_finding(&mut validation, prompt, &lint_finding(code, 1, "林霄", "name"));
        push_lint_finding(
            &mut validation,
            prompt,
            &lint_finding(code, 1, "老吴", "`老吴` in entities/pier.xml"),
        );
        push_lint_finding(
            &mut validation,
            prompt,
            &lint_finding(code, 1, "老吴", "`老吴` in entities/lamp.xml"),
        );
        assert!(validation.blocking.is_empty());
        assert_eq!(validation.warnings.len(), 3);
        assert_eq!(validation.warnings[2].message(), "`老吴` in entities/lamp.xml");
        assert_eq!(validation.warnings[0].field(), Some("pier/default"));
        assert!(validation.warnings[0].message().contains("`pier/default`"));
        assert!(validation.warnings[0].message().contains("`entities/pier.xml`"));
        assert_eq!(validation.warnings[1].message(), "`老吴` in entities/pier.xml");
        assert_eq!(validation.warnings[1].severity(), "warning");
    }

    #[test]
    fn linted_proposals_block_errors_and_keep_trigger_words_as_warnings() {
        let snapshot = project_model::update_snapshot(None, project_model::SemanticUpdate::new());
        let mut validation = empty_validation();
        lint_proposed_prompt(
            &mut validation,
            "雨夜，灯光 & 光晕。\n同上，她抬头。",
            GenerationKind::Video,
            &snapshot,
        );
        let codes = |diagnostics: &[PromptProposalDiagnostic]| {
            diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(codes(&validation.blocking), ["prompt.cross_clip_reference"]);
        assert_eq!(codes(&validation.warnings), ["prompt.trigger_word"]);
        assert!(validation.blocking[0].range().is_some());
    }

    #[test]
    fn session_header_id_ignores_invalid_or_missing_header_ids() {
        assert_eq!(
            session_header_id(b"{\"id\":\"chat-1\"}\n{\"id\":\"other\"}\n"),
            Some("chat-1".to_owned())
        );
        assert_eq!(session_header_id(b"{\"id\":\"\"}\n"), None);
        assert_eq!(session_header_id(b"{\"id\":\"bad/id\"}\n"), None);
        assert_eq!(session_header_id(b"not-json\n"), None);
    }

    #[tokio::test]
    async fn rename_prompt_help_session_to_same_symbol_is_noop() {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let installation = temp.path().join("installation");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&installation).expect("installation");
        let config = crate::AppConfig::new(
            data,
            installation,
            logging::LogConfig::new(temp.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(tokio::runtime::Handle::current());
        let mut app = crate::App::start(config, crate::PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        let project_dir = temp.path().join("project");
        std::fs::create_dir_all(&project_dir).expect("project dir");
        handle
            .create_semantic_project(
                crate::NewSemanticProject::new(project_dir.clone(), "PromptHelp")
                    .with_creative_defaults(project_model::CreativeDefaults::default()),
            )
            .await
            .expect("create project");
        let symbol = SymbolId::parse("shot01").expect("symbol");
        let session_file = SessionFile::prompt_help(symbol.as_str()).expect("session file");
        let sessions_dir = project_dir.join(".openflow/sessions");
        std::fs::create_dir_all(&sessions_dir).expect("sessions dir");
        let session_path = sessions_dir.join(session_file.as_str());
        std::fs::write(&session_path, b"session-data").expect("write session");
        handle
            .rename_prompt_help_session_in_runtime(&symbol, &symbol)
            .await
            .expect("same-symbol rename");
        assert_eq!(
            std::fs::read(&session_path).expect("read session"),
            b"session-data"
        );
        app.shutdown().await.expect("shutdown");
    }
}
