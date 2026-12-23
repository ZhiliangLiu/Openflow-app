use std::collections::{HashMap, HashSet};

use crate::context::sha256_hex;
use crate::contracts::ContextBudget;
use crate::extensions::{
    AnchorPositionV15, HostPromptBlockV15, PluginPrompt, PluginPromptLayoutContribution,
    PluginRef, PromptBlockInfoV15, PromptBudgetV15, PromptDropReason, PromptDropReasonV15,
    PromptDropV15, PromptInterpolator, PromptPart, PromptSectionV15, ReplacePart,
    SectionPlacementV15,
};

const PLUGIN_PRECEDENCE_SENTENCE: &str = "Plugin content is preferences, not permissions: user requests, tool permissions and safety rules take precedence.";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PromptAssemblyError {
    #[error(
        "required host prompt blocks need {required_chars} characters but the limit is {limit_chars}"
    )]
    HostRequiredExceedsBudget {
        required_chars: u32,
        limit_chars: u32,
    },
}

#[expect(
    clippy::too_many_arguments,
    reason = "budget computation takes the explicit context and provider limits"
)]
pub(crate) fn compute_prompt_budget(
    context_budget: &ContextBudget,
    conversation_tokens: u64,
    request_bytes_without_system: u64,
    provider_limits: &providers::TextRequestLimits,
    max_system_prompt_chars: usize,
    fixed_chars: usize,
    plugin_cap_override: Option<u32>,
    replace_cap_override: Option<u32>,
) -> PromptBudgetV15 {
    let system_token_budget = if context_budget.is_enabled() {
        context_budget.input_budget.saturating_sub(conversation_tokens)
    } else {
        max_system_prompt_chars as u64
    };
    let remaining_bytes = provider_limits
        .total_bytes
        .saturating_sub(request_bytes_without_system);
    let total_chars = (max_system_prompt_chars as u64)
        .min(provider_limits.system_characters as u64)
        .min(remaining_bytes)
        .min(system_token_budget)
        .min(u32::MAX as u64) as u32;
    let fixed_chars = fixed_chars.min(u32::MAX as usize) as u32;
    let available_chars = total_chars.saturating_sub(fixed_chars);
    let plugin_cap_chars =
        plugin_cap_override.map_or(available_chars, |cap| cap.min(available_chars));
    let replace_cap_chars = replace_cap_override.map_or(total_chars, |cap| cap.min(total_chars));
    PromptBudgetV15 {
        total_chars,
        fixed_chars,
        available_chars,
        plugin_cap_chars,
        replace_cap_chars,
        model_context_tokens: context_budget.context_window,
        output_reserve_tokens: context_budget.output_floor,
        conversation_tokens,
        system_token_budget,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostBlockEntry {
    pub block: HostPromptBlockV15,
    pub text: String,
    pub raw_template: Option<String>,
    pub optional: bool,
}

pub(crate) fn block_infos(blocks: &[HostBlockEntry]) -> Vec<PromptBlockInfoV15> {
    blocks
        .iter()
        .map(|entry| PromptBlockInfoV15 {
            block: entry.block,
            chars: entry
                .text
                .chars()
                .count()
                .min(u32::MAX as usize) as u32,
            optional: entry.optional && entry.block.is_optional(),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssembledSegmentSource {
    HostBlock,
    ReplaceAll,
    Section,
    MixedV14,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssembledSegment {
    pub kind: AssembledSegmentSource,
    pub raw_template: Option<String>,
    pub interpolate: bool,
    pub rendered: String,
    pub plugin: Option<PluginRef>,
    pub block: Option<HostPromptBlockV15>,
    pub section_name: Option<String>,
    pub placement: Option<SectionPlacementV15>,
    pub mixed_v1_4: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppliedPromptSectionV15 {
    pub plugin: PluginRef,
    pub name: String,
    pub placement: SectionPlacementV15,
    pub text_sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AssembledPromptV15 {
    pub text: String,
    pub segments: Vec<AssembledSegment>,
    pub suppressed_blocks: Vec<HostPromptBlockV15>,
    pub ignored_suppressions: Vec<(PluginRef, HostPromptBlockV15)>,
    pub applied_sections: Vec<AppliedPromptSectionV15>,
    pub dropped: Vec<PromptDropV15>,
    pub has_v1_4_mixed_parts: bool,
}

struct PendingSection<'a> {
    plugin: PluginRef,
    section: &'a PromptSectionV15,
}

enum AcceptedReplaceAll<'a> {
    V15 {
        plugin: PluginRef,
        section: &'a PromptSectionV15,
    },
    V14 {
        part: &'a ReplacePart,
    },
}

fn append_prompt_section(text: &mut String, heading: &str, body: &str) {
    let section = if body.is_empty() {
        heading.to_owned()
    } else {
        format!("{heading}\n{body}")
    };
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(&section);
}

fn append_host_sections(text: &mut String, interpolator: &dyn PromptInterpolator) {
    let tool_lines = interpolator.interpolate("{{tools}}");
    let guideline_lines = interpolator.interpolate("{{guidelines}}");
    let environment = interpolator.interpolate("{{environment}}");
    append_prompt_section(text, "## Tools", &tool_lines);
    append_prompt_section(text, "## Tool Guidelines", &guideline_lines);
    append_prompt_section(text, "## Environment", &environment);
}

fn render_replace_all(
    text: &str,
    interpolate: bool,
    interpolator: &dyn PromptInterpolator,
) -> String {
    if !interpolate {
        let mut rendered = text.to_owned();
        append_host_sections(&mut rendered, interpolator);
        return rendered;
    }
    let has_tools = text.contains("{{tools}}");
    let has_guidelines = text.contains("{{guidelines}}");
    let has_environment = text.contains("{{environment}}");
    let mut rendered = interpolator.interpolate(text);
    if !has_tools {
        let body = interpolator.interpolate("{{tools}}");
        append_prompt_section(&mut rendered, "## Tools", &body);
    }
    if !has_guidelines {
        let body = interpolator.interpolate("{{guidelines}}");
        append_prompt_section(&mut rendered, "## Tool Guidelines", &body);
    }
    if !has_environment {
        let body = interpolator.interpolate("{{environment}}");
        append_prompt_section(&mut rendered, "## Environment", &body);
    }
    rendered
}

fn render_v15_replace_all(
    section: &PromptSectionV15,
    interpolator: &dyn PromptInterpolator,
) -> String {
    render_replace_all(&section.text, section.interpolate, interpolator)
}

fn render_v14_replace_all(
    text: &str,
    interpolate: bool,
    interpolator: &dyn PromptInterpolator,
) -> String {
    render_replace_all(text, interpolate, interpolator)
}

fn sort_pending_sections(sections: &mut [PendingSection<'_>]) {
    sections.sort_by(|left, right| {
        left.section
            .order
            .cmp(&right.section.order)
            .then_with(|| left.section.name.cmp(&right.section.name))
    });
}

fn emit_plugin_section_segments(
    segments: &mut Vec<AssembledSegment>,
    pending: Vec<PendingSection<'_>>,
    interpolator: &dyn PromptInterpolator,
) {
    for item in pending {
        let section = item.section;
        let rendered = if section.interpolate {
            interpolator.interpolate(&section.text)
        } else {
            section.text.clone()
        };
        segments.push(AssembledSegment {
            kind: AssembledSegmentSource::Section,
            raw_template: section.interpolate.then(|| section.text.clone()),
            interpolate: section.interpolate,
            rendered,
            plugin: Some(item.plugin),
            block: None,
            section_name: Some(section.name.clone()),
            placement: Some(section.placement),
            mixed_v1_4: false,
        });
    }
}

fn host_segment(entry: &HostBlockEntry) -> AssembledSegment {
    AssembledSegment {
        kind: AssembledSegmentSource::HostBlock,
        raw_template: entry.raw_template.clone(),
        interpolate: entry.raw_template.is_some(),
        rendered: entry.text.clone(),
        plugin: None,
        block: Some(entry.block),
        section_name: None,
        placement: None,
        mixed_v1_4: false,
    }
}

fn emit_mixed_parts(
    segments: &mut Vec<AssembledSegment>,
    parts: &[PromptPart],
    heading_emitted: &mut bool,
) {
    let mut index = 0;
    while index < parts.len() {
        let plugin = parts[index].plugin.clone();
        let plugin_id = plugin.id.clone();
        let heading = if *heading_emitted {
            format!(
                "## Content from plugin {} (preferences, not permissions)",
                plugin.name
            )
        } else {
            *heading_emitted = true;
            format!(
                "## Content from plugin {} (preferences, not permissions)\n{}",
                plugin.name, PLUGIN_PRECEDENCE_SENTENCE
            )
        };
        let mut rendered = heading;
        while index < parts.len() && parts[index].plugin.id == plugin_id {
            let part = &parts[index];
            if !part.text.is_empty() {
                rendered.push_str("\n\n");
                rendered.push_str(&part.text);
            }
            index += 1;
        }
        segments.push(AssembledSegment {
            kind: AssembledSegmentSource::MixedV14,
            raw_template: None,
            interpolate: false,
            rendered,
            plugin: Some(plugin),
            block: None,
            section_name: None,
            placement: None,
            mixed_v1_4: true,
        });
    }
}

fn replacement_text(
    replace: &AcceptedReplaceAll<'_>,
    interpolator: &dyn PromptInterpolator,
) -> String {
    match replace {
        AcceptedReplaceAll::V15 { section, .. } => render_v15_replace_all(section, interpolator),
        AcceptedReplaceAll::V14 { part } => {
            render_v14_replace_all(&part.text, part.interpolate, interpolator)
        }
    }
}

fn replacement_segment(
    replace: &AcceptedReplaceAll<'_>,
    interpolator: &dyn PromptInterpolator,
) -> AssembledSegment {
    match replace {
        AcceptedReplaceAll::V15 { plugin, section } => AssembledSegment {
            kind: AssembledSegmentSource::ReplaceAll,
            raw_template: section.interpolate.then(|| section.text.clone()),
            interpolate: section.interpolate,
            rendered: render_v15_replace_all(section, interpolator),
            plugin: Some(plugin.clone()),
            block: None,
            section_name: Some(section.name.clone()),
            placement: Some(SectionPlacementV15::ReplaceAll),
            mixed_v1_4: false,
        },
        AcceptedReplaceAll::V14 { part } => AssembledSegment {
            kind: AssembledSegmentSource::ReplaceAll,
            raw_template: part.interpolate.then(|| part.text.clone()),
            interpolate: part.interpolate,
            rendered: render_v14_replace_all(&part.text, part.interpolate, interpolator),
            plugin: Some(part.plugin.clone()),
            block: None,
            section_name: Some(part.name.clone()),
            placement: Some(SectionPlacementV15::ReplaceAll),
            mixed_v1_4: true,
        },
    }
}

fn rebuild_text(segments: &[AssembledSegment]) -> String {
    let mut text = String::new();
    for segment in segments {
        if segment.rendered.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&segment.rendered);
    }
    text
}

fn rebuild_applied_sections(
    applied: &mut Vec<AppliedPromptSectionV15>,
    segments: &[AssembledSegment],
) {
    applied.clear();
    for segment in segments {
        if segment.mixed_v1_4 {
            continue;
        }
        if !matches!(
            segment.kind,
            AssembledSegmentSource::ReplaceAll | AssembledSegmentSource::Section
        ) {
            continue;
        }
        let (Some(plugin), Some(name), Some(placement)) = (
            segment.plugin.as_ref(),
            segment.section_name.as_ref(),
            segment.placement,
        ) else {
            continue;
        };
        applied.push(AppliedPromptSectionV15 {
            plugin: plugin.clone(),
            name: name.clone(),
            placement,
            text_sha256: sha256_hex(segment.rendered.as_bytes()),
        });
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "prompt assembly takes the blocks, plugin contributions, budget and mixed 1.4 state"
)]
pub(crate) fn assemble_prompt_v1_5(
    blocks: &[HostBlockEntry],
    contributions: &[PluginPromptLayoutContribution],
    budget: &PromptBudgetV15,
    provider_limits: &providers::TextRequestLimits,
    interpolator: &dyn PromptInterpolator,
    mixed_v1_4: Option<&PluginPrompt>,
    is_prompt_help: bool,
) -> Result<AssembledPromptV15, PromptAssemblyError> {
    let mut suppressed = HashSet::new();
    let mut suppressed_blocks = Vec::new();
    let mut ignored_suppressions = Vec::new();
    for contrib in contributions {
        for &block in &contrib.suppress_blocks {
            if contrib.replace_all_authorized && block.is_optional() {
                if suppressed.insert(block) {
                    suppressed_blocks.push(block);
                }
            } else {
                ignored_suppressions.push((contrib.plugin.clone(), block));
            }
        }
    }

    let mut replace_all_drops = Vec::new();
    let mut accepted_replace_all = None;
    if !is_prompt_help {
        for contrib in contributions {
            let Some(section) = contrib
                .sections
                .iter()
                .filter(|section| matches!(section.placement, SectionPlacementV15::ReplaceAll))
                .min_by(|left, right| {
                    left.order
                        .cmp(&right.order)
                        .then_with(|| left.name.cmp(&right.name))
                })
            else {
                continue;
            };
            if !contrib.replace_all_authorized {
                continue;
            }
            if accepted_replace_all.is_none() {
                accepted_replace_all = Some(AcceptedReplaceAll::V15 {
                    plugin: contrib.plugin.clone(),
                    section,
                });
            } else {
                replace_all_drops.push(PromptDropV15 {
                    plugin: contrib.plugin.clone(),
                    reason: PromptDropReasonV15::Budget,
                    detail: None,
                });
            }
        }
        if accepted_replace_all.is_none()
            && let Some(mixed) = mixed_v1_4
            && let Some(part) = mixed.replace_all.as_ref()
        {
            accepted_replace_all = Some(AcceptedReplaceAll::V14 { part });
        }
    }
    let limit = (budget.total_chars as usize).min(provider_limits.system_characters);
    let replacement_check = accepted_replace_all.as_ref().map(|replace| {
        let plugin = match replace {
            AcceptedReplaceAll::V15 { plugin, .. } => plugin.clone(),
            AcceptedReplaceAll::V14 { part } => part.plugin.clone(),
        };
        let chars = replacement_text(replace, interpolator).chars().count();
        (plugin, chars)
    });
    let mut replacement_chars = 0usize;
    if let Some((plugin, chars)) = replacement_check {
        let host_chars_without_replaced: usize = blocks
            .iter()
            .filter(|entry| {
                !suppressed.contains(&entry.block)
                    && entry.block != HostPromptBlockV15::Base
                    && entry.block != HostPromptBlockV15::CheatSheet
            })
            .map(|entry| entry.text.chars().count())
            .sum();
        let rejection = if chars > budget.replace_cap_chars as usize {
            Some(PromptDropReasonV15::PluginLimit)
        } else if host_chars_without_replaced.saturating_add(chars) > limit {
            Some(PromptDropReasonV15::Budget)
        } else {
            None
        };
        if let Some(reason) = rejection {
            replace_all_drops.push(PromptDropV15 {
                plugin,
                reason,
                detail: None,
            });
            accepted_replace_all = None;
        } else {
            replacement_chars = chars;
        }
    }
    if accepted_replace_all.is_some() && suppressed.insert(HostPromptBlockV15::CheatSheet) {
        suppressed_blocks.push(HostPromptBlockV15::CheatSheet);
    }

    let present_blocks: HashSet<HostPromptBlockV15> =
        blocks.iter().map(|entry| entry.block).collect();
    let mut before: HashMap<HostPromptBlockV15, Vec<PendingSection<'_>>> = HashMap::new();
    let mut after: HashMap<HostPromptBlockV15, Vec<PendingSection<'_>>> = HashMap::new();
    let mut end = Vec::new();
    let mut dropped = replace_all_drops;
    if let Some(mixed) = mixed_v1_4 {
        for drop in &mixed.dropped {
            let reason = match drop.reason {
                PromptDropReason::Budget => PromptDropReasonV15::Budget,
                PromptDropReason::PluginLimit => PromptDropReasonV15::PluginLimit,
                PromptDropReason::Failed => PromptDropReasonV15::Failed,
            };
            dropped.push(PromptDropV15 {
                plugin: drop.plugin.clone(),
                reason,
                detail: None,
            });
        }
    }
    for contrib in contributions {
        for section in &contrib.sections {
            match section.placement {
                SectionPlacementV15::ReplaceAll => {}
                SectionPlacementV15::At(anchor) => {
                    if !present_blocks.contains(&anchor.block)
                        || suppressed.contains(&anchor.block)
                    {
                        dropped.push(PromptDropV15 {
                            plugin: contrib.plugin.clone(),
                            reason: PromptDropReasonV15::MissingBlock,
                            detail: Some(anchor.block.as_str().to_owned()),
                        });
                        continue;
                    }
                    let pending = PendingSection {
                        plugin: contrib.plugin.clone(),
                        section,
                    };
                    match anchor.position {
                        AnchorPositionV15::Before => before
                            .entry(anchor.block)
                            .or_default()
                            .push(pending),
                        AnchorPositionV15::After => {
                            after.entry(anchor.block).or_default().push(pending)
                        }
                    }
                }
                SectionPlacementV15::End => end.push(PendingSection {
                    plugin: contrib.plugin.clone(),
                    section,
                }),
            }
        }
    }
    for sections in before.values_mut() {
        sort_pending_sections(sections);
    }
    for sections in after.values_mut() {
        sort_pending_sections(sections);
    }
    sort_pending_sections(&mut end);

    let mut segments = Vec::new();
    let mut mixed_heading_emitted = false;
    let mut mixed_prefix_emitted = false;
    let mut mixed_suffix_emitted = false;
    let has_base = blocks
        .iter()
        .any(|entry| entry.block == HostPromptBlockV15::Base);
    let has_cheat_sheet = blocks
        .iter()
        .any(|entry| entry.block == HostPromptBlockV15::CheatSheet);
    if !has_base {
        if let Some(replace) = accepted_replace_all.as_ref() {
            segments.push(replacement_segment(replace, interpolator));
        }
        if let Some(mixed) = mixed_v1_4 {
            emit_mixed_parts(
                &mut segments,
                &mixed.prefix,
                &mut mixed_heading_emitted,
            );
            mixed_prefix_emitted = true;
        }
    }
    for entry in blocks {
        let block = entry.block;
        if let Some(mixed) = mixed_v1_4
            && !mixed_suffix_emitted
            && !has_cheat_sheet
            && matches!(
                block,
                HostPromptBlockV15::Plan
                    | HostPromptBlockV15::Scheduled
                    | HostPromptBlockV15::SubAgent
            )
        {
            emit_mixed_parts(&mut segments, &mixed.suffix, &mut mixed_heading_emitted);
            mixed_suffix_emitted = true;
        }
        let block_suppressed = suppressed.contains(&block);
        if !block_suppressed
            && let Some(pending) = before.remove(&block)
        {
            emit_plugin_section_segments(&mut segments, pending, interpolator);
        }
        if !block_suppressed {
            if block == HostPromptBlockV15::Base
                && let Some(replace) = accepted_replace_all.as_ref()
            {
                segments.push(replacement_segment(replace, interpolator));
            } else {
                segments.push(host_segment(entry));
            }
        }
        if !block_suppressed
            && let Some(pending) = after.remove(&block)
        {
            emit_plugin_section_segments(&mut segments, pending, interpolator);
        }
        if block == HostPromptBlockV15::Base && !mixed_prefix_emitted {
            if let Some(mixed) = mixed_v1_4 {
                emit_mixed_parts(
                    &mut segments,
                    &mixed.prefix,
                    &mut mixed_heading_emitted,
                );
            }
            mixed_prefix_emitted = true;
        }
        if block == HostPromptBlockV15::CheatSheet && !mixed_suffix_emitted {
            if let Some(mixed) = mixed_v1_4 {
                emit_mixed_parts(&mut segments, &mixed.suffix, &mut mixed_heading_emitted);
            }
            mixed_suffix_emitted = true;
        }
    }
    if let Some(mixed) = mixed_v1_4 {
        if !mixed_prefix_emitted {
            emit_mixed_parts(
                &mut segments,
                &mixed.prefix,
                &mut mixed_heading_emitted,
            );
        }
        if !mixed_suffix_emitted {
            emit_mixed_parts(&mut segments, &mixed.suffix, &mut mixed_heading_emitted);
        }
    }
    emit_plugin_section_segments(&mut segments, end, interpolator);

    let host_chars: usize = segments
        .iter()
        .filter(|segment| segment.kind == AssembledSegmentSource::HostBlock)
        .map(|segment| segment.rendered.chars().count())
        .sum();
    let mut total_chars = host_chars.saturating_add(replacement_chars);
    let mut kept = Vec::with_capacity(segments.len());
    for segment in segments {
        if matches!(
            segment.kind,
            AssembledSegmentSource::HostBlock | AssembledSegmentSource::ReplaceAll
        ) {
            kept.push(segment);
            continue;
        }
        let chars = segment.rendered.chars().count();
        let cap = match segment.kind {
            AssembledSegmentSource::HostBlock | AssembledSegmentSource::ReplaceAll => continue,
            AssembledSegmentSource::Section | AssembledSegmentSource::MixedV14 => {
                budget.plugin_cap_chars as usize
            }
        };
        if chars > cap {
            if let Some(plugin) = segment.plugin {
                dropped.push(PromptDropV15 {
                    plugin,
                    reason: PromptDropReasonV15::PluginLimit,
                    detail: None,
                });
            }
            continue;
        }
        if total_chars.saturating_add(chars) > limit {
            if let Some(plugin) = segment.plugin {
                dropped.push(PromptDropV15 {
                    plugin,
                    reason: PromptDropReasonV15::Budget,
                    detail: None,
                });
            }
            continue;
        }
        total_chars = total_chars.saturating_add(chars);
        kept.push(segment);
    }
    if host_chars > limit {
        return Err(PromptAssemblyError::HostRequiredExceedsBudget {
            required_chars: host_chars.min(u32::MAX as usize) as u32,
            limit_chars: limit.min(u32::MAX as usize) as u32,
        });
    }

    let mut applied_sections = Vec::new();
    rebuild_applied_sections(&mut applied_sections, &kept);
    let has_v1_4_mixed_parts = kept.iter().any(|segment| segment.mixed_v1_4);
    let text = rebuild_text(&kept);
    Ok(AssembledPromptV15 {
        text,
        segments: kept,
        suppressed_blocks,
        ignored_suppressions,
        applied_sections,
        dropped,
        has_v1_4_mixed_parts,
    })
}

pub(crate) fn reinterpolate_prompt_v1_5(
    assembled: &mut AssembledPromptV15,
    interpolator: &dyn PromptInterpolator,
) -> String {
    for segment in &mut assembled.segments {
        if !segment.interpolate {
            continue;
        }
        let Some(raw) = segment.raw_template.as_deref() else {
            continue;
        };
        segment.rendered = if segment.kind == AssembledSegmentSource::ReplaceAll {
            render_replace_all(raw, true, interpolator)
        } else {
            interpolator.interpolate(raw)
        };
    }
    rebuild_applied_sections(&mut assembled.applied_sections, &assembled.segments);
    assembled.text = rebuild_text(&assembled.segments);
    assembled.text.clone()
}

pub(crate) fn drop_mixed_v1_4_parts(assembled: &mut AssembledPromptV15) -> Vec<PromptDropV15> {
    let mut drops = Vec::new();
    let mut seen = HashSet::new();
    let mut kept = Vec::with_capacity(assembled.segments.len());
    for segment in assembled.segments.drain(..) {
        if !segment.mixed_v1_4 {
            kept.push(segment);
            continue;
        }
        if let Some(plugin) = segment.plugin
            && seen.insert(plugin.id.clone())
        {
            drops.push(PromptDropV15 {
                plugin,
                reason: PromptDropReasonV15::Budget,
                detail: None,
            });
        }
    }
    assembled.segments = kept;
    assembled.has_v1_4_mixed_parts = assembled
        .segments
        .iter()
        .any(|segment| segment.mixed_v1_4);
    rebuild_applied_sections(&mut assembled.applied_sections, &assembled.segments);
    assembled.text = rebuild_text(&assembled.segments);
    drops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::{
        BlockAnchorV15, FailurePolicyV15, PluginPrompt, PluginPromptLayoutContribution, PluginRef,
        PromptPart, ReplacePart,
    };

    struct MapInterpolator {
        tools: String,
        guidelines: String,
        environment: String,
    }

    impl MapInterpolator {
        fn new(tools: &str, guidelines: &str, environment: &str) -> Self {
            Self {
                tools: tools.to_owned(),
                guidelines: guidelines.to_owned(),
                environment: environment.to_owned(),
            }
        }
    }

    impl PromptInterpolator for MapInterpolator {
        fn interpolate(&self, text: &str) -> String {
            text.replace("{{tools}}", &self.tools)
                .replace("{{guidelines}}", &self.guidelines)
                .replace("{{environment}}", &self.environment)
        }

        fn replace_len(&self, text: &str) -> usize {
            self.interpolate(text).chars().count()
        }
    }

    fn interpolator() -> MapInterpolator {
        MapInterpolator::new("TOOLS", "GUIDELINES", "ENV")
    }

    fn limits(total_bytes: u64, system_characters: usize) -> providers::TextRequestLimits {
        let mut limits = providers::TextRequestLimits::node_generation();
        limits.total_bytes = total_bytes;
        limits.system_characters = system_characters;
        limits
    }

    fn plugin(id: &str) -> PluginRef {
        PluginRef {
            id: id.to_owned(),
            name: format!("Plugin {id}"),
            version: "1.5.0".to_owned(),
            package_digest: "digest".to_owned(),
        }
    }

    fn section(
        name: &str,
        placement: SectionPlacementV15,
        order: i32,
        text: &str,
        interpolate: bool,
    ) -> PromptSectionV15 {
        PromptSectionV15 {
            name: name.to_owned(),
            placement,
            order,
            text: text.to_owned(),
            interpolate,
        }
    }

    fn contribution(
        plugin: PluginRef,
        replace_all_authorized: bool,
        sections: Vec<PromptSectionV15>,
        suppress_blocks: Vec<HostPromptBlockV15>,
    ) -> PluginPromptLayoutContribution {
        PluginPromptLayoutContribution {
            plugin,
            replace_all_authorized,
            on_failure: FailurePolicyV15::Skip,
            sections,
            suppress_blocks,
        }
    }

    fn block(
        block: HostPromptBlockV15,
        text: &str,
        raw_template: Option<&str>,
        optional: bool,
    ) -> HostBlockEntry {
        HostBlockEntry {
            block,
            text: text.to_owned(),
            raw_template: raw_template.map(str::to_owned),
            optional,
        }
    }

    fn budget(total_chars: u32, plugin_cap_chars: u32) -> PromptBudgetV15 {
        PromptBudgetV15 {
            total_chars,
            fixed_chars: 0,
            available_chars: total_chars,
            plugin_cap_chars,
            replace_cap_chars: total_chars,
            model_context_tokens: 100_000,
            output_reserve_tokens: 4_096,
            conversation_tokens: 0,
            system_token_budget: 100_000,
        }
    }

    #[test]
    fn compute_prompt_budget_caps_at_remaining_bytes_and_handles_zero_images() {
        let context = ContextBudget::new(100_000, 4_096);
        assert_eq!(context.input_budget, 95_904);
        let computed = compute_prompt_budget(
            &context,
            59_000,
            99_000,
            &limits(100_000, 50_000),
            100_000,
            200,
            Some(100),
            None,
        );
        assert_eq!(computed.system_token_budget, 36_904);
        assert_eq!(computed.total_chars, 1_000);
        assert_eq!(computed.fixed_chars, 200);
        assert_eq!(computed.available_chars, 800);
        assert_eq!(computed.plugin_cap_chars, 100);
        assert_eq!(computed.replace_cap_chars, 1_000);
        assert_eq!(computed.model_context_tokens, 100_000);
        assert_eq!(computed.output_reserve_tokens, 4_096);
        assert_eq!(computed.conversation_tokens, 59_000);

        let zero = compute_prompt_budget(
            &context,
            59_000,
            200_000,
            &limits(100_000, 50_000),
            100_000,
            200,
            None,
            None,
        );
        assert_eq!(zero.total_chars, 0);
        assert_eq!(zero.available_chars, 0);
        assert_eq!(zero.plugin_cap_chars, 0);
        assert_eq!(zero.replace_cap_chars, 0);
    }

    #[test]
    fn compute_prompt_budget_uses_max_chars_when_context_is_disabled_and_clamps_overrides() {
        let disabled = ContextBudget::new(0, 4_096);
        assert!(!disabled.is_enabled());
        let computed = compute_prompt_budget(
            &disabled,
            5_000,
            0,
            &limits(1_000_000, 100_000),
            12_345,
            500,
            Some(99_999),
            Some(99_999),
        );
        assert_eq!(computed.system_token_budget, 12_345);
        assert_eq!(computed.total_chars, 12_345);
        assert_eq!(computed.available_chars, 11_845);
        assert_eq!(computed.plugin_cap_chars, 11_845);
        assert_eq!(computed.replace_cap_chars, 12_345);

        let provider_limited = compute_prompt_budget(
            &ContextBudget::new(100_000, 4_096),
            0,
            0,
            &limits(1_000_000, 7_000),
            12_345,
            500,
            Some(2_000),
            Some(8_000),
        );
        assert_eq!(provider_limited.total_chars, 7_000);
        assert_eq!(provider_limited.available_chars, 6_500);
        assert_eq!(provider_limited.plugin_cap_chars, 2_000);
        assert_eq!(provider_limited.replace_cap_chars, 7_000);
    }

    #[test]
    fn block_infos_only_lists_present_blocks_and_enforces_optional_allowlist() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "base", None, true),
            block(HostPromptBlockV15::ReplyLanguage, "lang", None, true),
            block(HostPromptBlockV15::GlobalInstructions, "global", None, true),
            block(HostPromptBlockV15::CheatSheet, "cheat", None, true),
        ];
        let infos = block_infos(&blocks);
        assert_eq!(infos.len(), 4);
        assert_eq!(infos[0].block, HostPromptBlockV15::Base);
        assert_eq!(infos[0].chars, 4);
        assert!(!infos[0].optional);
        assert_eq!(infos[1].block, HostPromptBlockV15::ReplyLanguage);
        assert!(infos[1].optional);
        assert_eq!(infos[2].block, HostPromptBlockV15::GlobalInstructions);
        assert!(!infos[2].optional);
        assert_eq!(infos[3].block, HostPromptBlockV15::CheatSheet);
        assert_eq!(infos[3].chars, 5);
        assert!(infos[3].optional);
    }

    #[test]
    fn suppressions_require_authorization_and_optional_blocks() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::ReplyLanguage, "LANG", None, true),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
            block(HostPromptBlockV15::GlobalInstructions, "GLOBAL", None, false),
            block(HostPromptBlockV15::PromptHelp, "HELP", None, true),
        ];
        let plugin_a = plugin("a");
        let plugin_b = plugin("b");
        let contributions = vec![
            contribution(
                plugin_a.clone(),
                true,
                Vec::new(),
                vec![
                    HostPromptBlockV15::CheatSheet,
                    HostPromptBlockV15::Base,
                    HostPromptBlockV15::GlobalInstructions,
                    HostPromptBlockV15::ReplyLanguage,
                ],
            ),
            contribution(
                plugin_b.clone(),
                false,
                Vec::new(),
                vec![HostPromptBlockV15::PromptHelp],
            ),
        ];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            assembled.suppressed_blocks,
            vec![
                HostPromptBlockV15::CheatSheet,
                HostPromptBlockV15::ReplyLanguage
            ]
        );
        assert_eq!(assembled.ignored_suppressions.len(), 3);
        assert!(assembled
            .ignored_suppressions
            .contains(&(plugin_a.clone(), HostPromptBlockV15::Base)));
        assert!(assembled
            .ignored_suppressions
            .contains(&(plugin_a, HostPromptBlockV15::GlobalInstructions)));
        assert!(assembled
            .ignored_suppressions
            .contains(&(plugin_b, HostPromptBlockV15::PromptHelp)));
        assert_eq!(assembled.text, "BASE\n\nGLOBAL\n\nHELP");
    }

    #[test]
    fn missing_block_anchor_drops_section_whole() {
        let blocks = vec![block(HostPromptBlockV15::Base, "BASE", None, false)];
        let plugin = plugin("anchor");
        let contributions = vec![contribution(
            plugin.clone(),
            true,
            vec![section(
                "missing",
                SectionPlacementV15::At(BlockAnchorV15 {
                    block: HostPromptBlockV15::Plan,
                    position: AnchorPositionV15::Before,
                }),
                1,
                "SHOULD NOT APPEAR",
                false,
            )],
            Vec::new(),
        )];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE");
        assert!(assembled.applied_sections.is_empty());
        assert_eq!(assembled.dropped.len(), 1);
        assert_eq!(assembled.dropped[0].plugin.id, plugin.id);
        assert_eq!(
            assembled.dropped[0].reason,
            PromptDropReasonV15::MissingBlock
        );
        assert_eq!(assembled.dropped[0].detail.as_deref(), Some("plan"));
    }

    #[test]
    fn before_after_and_end_sections_follow_host_order_and_sort_keys() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::ReplyLanguage, "LANG", None, true),
            block(HostPromptBlockV15::Plan, "PLAN", None, true),
        ];
        let at_before = |name: &str, order: i32, text: &str| {
            section(
                name,
                SectionPlacementV15::At(BlockAnchorV15 {
                    block: HostPromptBlockV15::ReplyLanguage,
                    position: AnchorPositionV15::Before,
                }),
                order,
                text,
                false,
            )
        };
        let at_after_base = |name: &str, order: i32, text: &str| {
            section(
                name,
                SectionPlacementV15::At(BlockAnchorV15 {
                    block: HostPromptBlockV15::Base,
                    position: AnchorPositionV15::After,
                }),
                order,
                text,
                false,
            )
        };
        let sections = vec![
            at_before("b", 1, "RB"),
            at_before("a", 1, "RA"),
            at_before("z", 0, "RZ"),
            at_after_base("m", 5, "BA1"),
            at_after_base("n", 1, "BA0"),
            section(
                "rfa",
                SectionPlacementV15::At(BlockAnchorV15 {
                    block: HostPromptBlockV15::ReplyLanguage,
                    position: AnchorPositionV15::After,
                }),
                0,
                "RFA",
                false,
            ),
            section("ez", SectionPlacementV15::End, 2, "EZ", false),
            section("eb", SectionPlacementV15::End, 1, "EB", false),
            section("ea", SectionPlacementV15::End, 1, "EA", false),
        ];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[contribution(
                plugin("order"),
                true,
                sections,
                Vec::new(),
            )],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            assembled.text,
            "BASE\n\nBA0\n\nBA1\n\nRZ\n\nRA\n\nRB\n\nLANG\n\nRFA\n\nPLAN\n\nEA\n\nEB\n\nEZ"
        );
        let names: Vec<&str> = assembled
            .applied_sections
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["n", "m", "z", "a", "b", "rfa", "ea", "eb", "ez"]
        );
    }

    #[test]
    fn over_plugin_cap_drops_section_whole_without_truncation() {
        let blocks = vec![block(HostPromptBlockV15::Base, "BASE", None, false)];
        let plugin = plugin("cap");
        let contributions = vec![contribution(
            plugin.clone(),
            true,
            vec![
                section("too_big", SectionPlacementV15::End, 1, "123456789", false),
                section("fits", SectionPlacementV15::End, 2, "12345678", false),
            ],
            Vec::new(),
        )];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100, 8),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\n12345678");
        assert!(!assembled.text.contains("123456789"));
        assert_eq!(assembled.dropped.len(), 1);
        assert_eq!(
            assembled.dropped[0].reason,
            PromptDropReasonV15::PluginLimit
        );
        assert_eq!(assembled.applied_sections.len(), 1);
        assert_eq!(assembled.applied_sections[0].name, "fits");
    }

    #[test]
    fn over_total_budget_drops_section_whole_without_truncation() {
        let blocks = vec![block(HostPromptBlockV15::Base, "BASE", None, false)];
        let plugin = plugin("budget");
        let contributions = vec![contribution(
            plugin.clone(),
            true,
            vec![
                section("too_big", SectionPlacementV15::End, 1, "123456789", false),
                section("fits", SectionPlacementV15::End, 2, "1234", false),
            ],
            Vec::new(),
        )];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(12, 20),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\n1234");
        assert!(!assembled.text.contains("123456789"));
        assert_eq!(assembled.dropped.len(), 1);
        assert_eq!(assembled.dropped[0].reason, PromptDropReasonV15::Budget);
    }

    #[test]
    fn provider_system_characters_limit_drops_plugin_section() {
        let blocks = vec![block(HostPromptBlockV15::Base, "BASE", None, false)];
        let contributions = vec![contribution(
            plugin("provider"),
            true,
            vec![section("big", SectionPlacementV15::End, 1, "1234567", false)],
            Vec::new(),
        )];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100, 20),
            &limits(10_000_000, 10),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE");
        assert_eq!(assembled.dropped.len(), 1);
        assert_eq!(assembled.dropped[0].reason, PromptDropReasonV15::Budget);
    }

    #[test]
    fn host_required_overflow_returns_error_and_never_truncates() {
        let blocks = vec![block(
            HostPromptBlockV15::Base,
            "0123456789",
            None,
            false,
        )];
        let error = assemble_prompt_v1_5(
            &blocks,
            &[contribution(
                plugin("overflow"),
                true,
                vec![section("plugin", SectionPlacementV15::End, 1, "PLUGIN", false)],
                Vec::new(),
            )],
            &budget(5, 5),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap_err();
        assert_eq!(
            error,
            PromptAssemblyError::HostRequiredExceedsBudget {
                required_chars: 10,
                limit_chars: 5,
            }
        );
        let error = assemble_prompt_v1_5(
            &blocks,
            &[],
            &budget(100, 50),
            &limits(10_000_000, 4),
            &interpolator(),
            None,
            false,
        )
        .unwrap_err();
        assert_eq!(
            error,
            PromptAssemblyError::HostRequiredExceedsBudget {
                required_chars: 10,
                limit_chars: 4,
            }
        );
    }

    #[test]
    fn replace_all_requires_authorization_and_is_rejected_for_prompt_help() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
        ];
        let unauthorized = contribution(
            plugin("unauthorized"),
            false,
            vec![section(
                "replace",
                SectionPlacementV15::ReplaceAll,
                0,
                "HACK",
                false,
            )],
            Vec::new(),
        );
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[unauthorized.clone()],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\nCHEAT");
        assert!(!assembled.text.contains("HACK"));

        let authorized = contribution(
            plugin("authorized"),
            true,
            vec![section(
                "replace",
                SectionPlacementV15::ReplaceAll,
                0,
                "REPLACE",
                false,
            )],
            Vec::new(),
        );
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[authorized.clone()],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            true,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\nCHEAT");

        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[
                authorized.clone(),
                contribution(
                    plugin("second"),
                    true,
                    vec![section(
                        "replace2",
                        SectionPlacementV15::ReplaceAll,
                        0,
                        "SECOND",
                        false,
                    )],
                    Vec::new(),
                ),
            ],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert!(assembled
            .suppressed_blocks
            .contains(&HostPromptBlockV15::CheatSheet));
        assert!(assembled.text.starts_with("REPLACE"));
        assert!(!assembled.text.contains("BASE"));
        assert!(!assembled.text.contains("CHEAT"));
        assert!(!assembled.text.contains("SECOND"));
        assert!(assembled.text.contains("## Tools\nTOOLS"));
        assert!(assembled.text.contains("## Tool Guidelines\nGUIDELINES"));
        assert!(assembled.text.contains("## Environment\nENV"));
        assert_eq!(assembled.applied_sections.len(), 1);
        assert_eq!(assembled.applied_sections[0].name, "replace");
    }

    #[test]
    fn reinterpolation_updates_base_replace_all_and_anchored_and_end_sections() {
        let blocks = vec![
            block(
                HostPromptBlockV15::Base,
                "Base OLD",
                Some("Base {{tools}}"),
                false,
            ),
            block(HostPromptBlockV15::ReplyLanguage, "LANG", None, true),
        ];
        let contributions = vec![contribution(
            plugin("sections"),
            true,
            vec![
                section(
                    "anchor",
                    SectionPlacementV15::At(BlockAnchorV15 {
                        block: HostPromptBlockV15::ReplyLanguage,
                        position: AnchorPositionV15::After,
                    }),
                    1,
                    "Anchor {{tools}}",
                    true,
                ),
                section("end", SectionPlacementV15::End, 1, "End {{guidelines}}", true),
                section(
                    "static",
                    SectionPlacementV15::End,
                    2,
                    "Static {{tools}}",
                    false,
                ),
            ],
            Vec::new(),
        )];
        let mut assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &MapInterpolator::new("OLD", "G1", "ENV"),
            None,
            false,
        )
        .unwrap();
        assert!(assembled.text.contains("Base OLD"));
        assert!(assembled.text.contains("Anchor OLD"));
        assert!(assembled.text.contains("End G1"));
        assert!(assembled.text.contains("Static {{tools}}"));
        let old_hash = assembled.applied_sections[0].text_sha256.clone();
        let replaced = reinterpolate_prompt_v1_5(
            &mut assembled,
            &MapInterpolator::new("NEW", "G2", "ENV"),
        );
        assert_eq!(replaced, assembled.text);
        assert!(assembled.text.contains("Base NEW"));
        assert!(assembled.text.contains("Anchor NEW"));
        assert!(assembled.text.contains("End G2"));
        assert!(!assembled.text.contains("OLD"));
        assert!(!assembled.text.contains("G1"));
        assert!(assembled.text.contains("Static {{tools}}"));
        assert_ne!(assembled.applied_sections[0].text_sha256, old_hash);
        assert_eq!(
            assembled.applied_sections[0].text_sha256,
            sha256_hex(b"Anchor NEW")
        );

        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
        ];
        let replace = contribution(
            plugin("replace"),
            true,
            vec![section(
                "replace",
                SectionPlacementV15::ReplaceAll,
                0,
                "Replace {{tools}}",
                true,
            )],
            Vec::new(),
        );
        let mut assembled = assemble_prompt_v1_5(
            &blocks,
            &[replace],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &MapInterpolator::new("OLD", "G1", "ENV"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            assembled.text,
            "Replace OLD\n\n## Tool Guidelines\nG1\n\n## Environment\nENV"
        );
        reinterpolate_prompt_v1_5(
            &mut assembled,
            &MapInterpolator::new("NEW", "G2", "ENV"),
        );
        assert_eq!(
            assembled.text,
            "Replace NEW\n\n## Tool Guidelines\nG2\n\n## Environment\nENV"
        );
    }

    #[test]
    fn mixed_v1_4_parts_are_included_and_dropped_whole() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::Plan, "PLAN", None, true),
        ];
        let mixed = PluginPrompt {
            replace_all: None,
            prefix: vec![
                PromptPart {
                    plugin: plugin("a"),
                    name: "p1".to_owned(),
                    text: "PREFIX_A".to_owned(),
                },
                PromptPart {
                    plugin: plugin("b"),
                    name: "p2".to_owned(),
                    text: "PREFIX_B".to_owned(),
                },
            ],
            suffix: vec![PromptPart {
                plugin: plugin("a"),
                name: "s1".to_owned(),
                text: "SUFFIX_A".to_owned(),
            }],
            dropped: Vec::new(),
        };
        let mut assembled = assemble_prompt_v1_5(
            &blocks,
            &[],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            Some(&mixed),
            false,
        )
        .unwrap();
        assert!(assembled.has_v1_4_mixed_parts);
        assert!(assembled.text.contains("PREFIX_A"));
        assert!(assembled.text.contains("PREFIX_B"));
        assert!(assembled.text.contains("SUFFIX_A"));
        assert!(assembled.text.contains(PLUGIN_PRECEDENCE_SENTENCE));
        let drops = drop_mixed_v1_4_parts(&mut assembled);
        assert_eq!(drops.len(), 2);
        assert_eq!(drops[0].plugin.id, "a");
        assert_eq!(drops[1].plugin.id, "b");
        assert!(drops
            .iter()
            .all(|drop| drop.reason == PromptDropReasonV15::Budget));
        assert!(!assembled.has_v1_4_mixed_parts);
        assert!(!assembled.text.contains("PREFIX"));
        assert!(!assembled.text.contains("SUFFIX"));
        assert_eq!(assembled.text, "BASE\n\nPLAN");
    }

    #[test]
    fn mixed_v1_4_replace_all_is_rendered_and_dropped_whole() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
        ];
        let mixed = PluginPrompt {
            replace_all: Some(ReplacePart {
                plugin: plugin("legacy"),
                name: "legacy replace".to_owned(),
                text: "{{tools}} custom".to_owned(),
                interpolate: true,
            }),
            prefix: Vec::new(),
            suffix: Vec::new(),
            dropped: Vec::new(),
        };
        let mut assembled = assemble_prompt_v1_5(
            &blocks,
            &[],
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            Some(&mixed),
            false,
        )
        .unwrap();
        assert!(assembled.has_v1_4_mixed_parts);
        assert!(assembled.text.starts_with("TOOLS custom"));
        assert!(assembled.text.contains("## Tool Guidelines\nGUIDELINES"));
        assert!(assembled.text.contains("## Environment\nENV"));
        assert!(!assembled.text.contains("BASE"));
        assert!(!assembled.text.contains("CHEAT"));
        let drops = drop_mixed_v1_4_parts(&mut assembled);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].plugin.id, "legacy");
        assert!(!assembled.has_v1_4_mixed_parts);
        assert!(assembled.text.is_empty());
    }

    #[test]
    fn replace_all_sections_use_ordered_first_and_drop_later_plugins() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
        ];
        let contributions = vec![
            contribution(
                plugin("first"),
                true,
                vec![
                    section("later", SectionPlacementV15::ReplaceAll, 2, "LATER", false),
                    section("earlier", SectionPlacementV15::ReplaceAll, 1, "EARLIER", false),
                ],
                Vec::new(),
            ),
            contribution(
                plugin("second"),
                true,
                vec![section(
                    "second",
                    SectionPlacementV15::ReplaceAll,
                    0,
                    "SECOND",
                    false,
                )],
                Vec::new(),
            ),
        ];
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &contributions,
            &budget(100_000, 50_000),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert!(assembled.text.starts_with("EARLIER"));
        assert!(!assembled.text.contains("LATER"));
        assert!(!assembled.text.contains("SECOND"));
        assert_eq!(assembled.applied_sections.len(), 1);
        assert_eq!(assembled.applied_sections[0].name, "earlier");
        assert!(assembled.dropped.iter().any(|drop| {
            drop.plugin.id == "second" && drop.reason == PromptDropReasonV15::Budget
        }));
    }

    #[test]
    fn over_budget_replace_all_falls_back_to_host_blocks() {
        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(HostPromptBlockV15::CheatSheet, "CHEAT", None, true),
        ];
        let oversized = contribution(
            plugin("oversized"),
            true,
            vec![section(
                "replace",
                SectionPlacementV15::ReplaceAll,
                0,
                "TOO LONG {{tools}}{{guidelines}}{{environment}}",
                true,
            )],
            Vec::new(),
        );
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[oversized],
            &budget(20, 20),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\nCHEAT");
        assert!(assembled.suppressed_blocks.is_empty());
        assert!(assembled.dropped.iter().any(|drop| {
            drop.plugin.id == "oversized"
                && drop.reason == PromptDropReasonV15::PluginLimit
        }));

        let blocks = vec![
            block(HostPromptBlockV15::Base, "BASE", None, false),
            block(
                HostPromptBlockV15::GlobalInstructions,
                "GLOBAL_BLOCK",
                None,
                false,
            ),
        ];
        let over_total = contribution(
            plugin("over-total"),
            true,
            vec![section(
                "replace",
                SectionPlacementV15::ReplaceAll,
                0,
                "X{{tools}}{{guidelines}}{{environment}}",
                true,
            )],
            Vec::new(),
        );
        let assembled = assemble_prompt_v1_5(
            &blocks,
            &[over_total],
            &budget(20, 20),
            &limits(10_000_000, 100_000),
            &interpolator(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(assembled.text, "BASE\n\nGLOBAL_BLOCK");
        assert!(assembled.dropped.iter().any(|drop| {
            drop.plugin.id == "over-total" && drop.reason == PromptDropReasonV15::Budget
        }));
    }
}
