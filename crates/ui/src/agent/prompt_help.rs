use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{ElementExt as _, Scrollbar, ScrollbarMode, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, Entity, EventEmitter, Focusable as _, Font,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, TextRun, Window, deferred, div, font, rems,
};
use project_model::{GenerationKind, SemanticSnapshot, SymbolId, completion_context};
use rich_text::{EditorEvent, RichTextEditor, SourceHighlight, SourceHighlightTone};
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::agent::cards::render_thinking_pulse;
use crate::agent::composer::{
    AtTrigger, AtTriggerKind, MentionKeyAction, MentionPickOutcome, MentionSurface, PendingMention,
    active_mention_key_action, apply_mention_candidate, has_real_input, matches_template,
    outgoing_text, parse_at_trigger, render_pending_mention_tray, scope_breadcrumb,
    unified_candidates,
};
use crate::agent::markdown_block::{
    CachedStyledText, ChatTextSelectionHandle, render_markdown_block, selectable_alert,
    styled_plain_text,
};
use crate::design::icons::{Concept, concept};
use crate::design::mention_picker::{
    MentionCandidateKind, MentionPicker, MentionState, canvas_image_candidates,
    completion_with_recency_in_scope, format_diagnostic_parts, mention_refinement_marker,
    reference_addresses, reference_catalog_in_scope, reopen_closed_chip_for_refinement_in_scope,
    with_description_only, without_document_references,
};
use crate::design::reference_details::AttachedOverlay;
use crate::design::toast::Toast;
use crate::design::{
    ActionState, IconButton, InlineAlert, MultiStateButton, ReferenceAnchor, StatusTone, Surface,
    SurfaceVariant, action_button_sized, apply_mention, diagnostic_key, scaled, text_scale,
    typography,
};
use crate::i18n::localize_error;
use crate::state::preferences::{AGENT_DEFAULT_MODEL_KEY, agent_model_key};
use crate::state::{AppState, UiPreferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffKind {
    Equal,
    Insert,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffSegment {
    pub(crate) kind: DiffKind,
    pub(crate) text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProposalDiffDisplay {
    pub(crate) source: String,
    pub(crate) highlights: Vec<SourceHighlight>,
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

fn is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af
    )
}

fn tokenize_diff(source: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    let mut kind = 0u8;
    let mut index = 0usize;
    while index < source.len() {
        let Some(character) = source[index..].chars().next() else {
            break;
        };
        if character == '@'
            && source[index..].starts_with("@{")
            && let Some(close) = source[index + 2..].find('}')
        {
            if let Some(start) = start.take() {
                tokens.push(&source[start..index]);
            }
            kind = 0;
            let end = index + 2 + close + 1;
            tokens.push(&source[index..end]);
            index = end;
            continue;
        }
        let next_index = index + character.len_utf8();
        let next_kind = if character.is_whitespace() {
            1
        } else if is_cjk(character) {
            2
        } else if character.is_alphanumeric() || character == '_' {
            3
        } else {
            4
        };
        if kind != 0 && next_kind != kind {
            if let Some(start) = start.take() {
                tokens.push(&source[start..index]);
            }
        }
        if next_kind == 2 || next_kind == 4 {
            tokens.push(&source[index..next_index]);
            kind = 0;
        } else {
            if start.is_none() {
                start = Some(index);
            }
            kind = next_kind;
        }
        index = next_index;
    }
    if let Some(start) = start {
        tokens.push(&source[start..]);
    }
    tokens
}

fn push_diff_segment(segments: &mut Vec<DiffSegment>, kind: DiffKind, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    segments.push(DiffSegment {
        kind,
        text: text.to_owned(),
    });
}

pub(crate) fn word_diff(before: &str, after: &str) -> Vec<DiffSegment> {
    if before == after {
        return if before.is_empty() {
            Vec::new()
        } else {
            vec![DiffSegment {
                kind: DiffKind::Equal,
                text: before.to_owned(),
            }]
        };
    }
    let left = tokenize_diff(before);
    let right = tokenize_diff(after);
    let mut prefix = 0;
    while prefix < left.len() && prefix < right.len() && left[prefix] == right[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < left.len().saturating_sub(prefix)
        && suffix < right.len().saturating_sub(prefix)
        && left[left.len() - suffix - 1] == right[right.len() - suffix - 1]
    {
        suffix += 1;
    }
    let left_mid = &left[prefix..left.len() - suffix];
    let right_mid = &right[prefix..right.len() - suffix];
    let mut segments = Vec::new();
    for token in &left[..prefix] {
        push_diff_segment(&mut segments, DiffKind::Equal, token);
    }
    let product = left_mid.len().saturating_mul(right_mid.len());
    if product <= 4_000_000 {
        let rows = left_mid.len() + 1;
        let columns = right_mid.len() + 1;
        let mut lengths = vec![0u16; rows * columns];
        for left_index in (0..left_mid.len()).rev() {
            for right_index in (0..right_mid.len()).rev() {
                lengths[left_index * columns + right_index] =
                    if left_mid[left_index] == right_mid[right_index] {
                        lengths[(left_index + 1) * columns + right_index + 1].saturating_add(1)
                    } else {
                        lengths[(left_index + 1) * columns + right_index]
                            .max(lengths[left_index * columns + right_index + 1])
                    };
            }
        }
        let mut left_index = 0usize;
        let mut right_index = 0usize;
        while left_index < left_mid.len() && right_index < right_mid.len() {
            if left_mid[left_index] == right_mid[right_index] {
                push_diff_segment(&mut segments, DiffKind::Equal, left_mid[left_index]);
                left_index += 1;
                right_index += 1;
            } else if lengths[(left_index + 1) * columns + right_index]
                >= lengths[left_index * columns + right_index + 1]
            {
                push_diff_segment(&mut segments, DiffKind::Delete, left_mid[left_index]);
                left_index += 1;
            } else {
                push_diff_segment(&mut segments, DiffKind::Insert, right_mid[right_index]);
                right_index += 1;
            }
        }
        while left_index < left_mid.len() {
            push_diff_segment(&mut segments, DiffKind::Delete, left_mid[left_index]);
            left_index += 1;
        }
        while right_index < right_mid.len() {
            push_diff_segment(&mut segments, DiffKind::Insert, right_mid[right_index]);
            right_index += 1;
        }
    } else {
        for token in left_mid {
            push_diff_segment(&mut segments, DiffKind::Delete, token);
        }
        for token in right_mid {
            push_diff_segment(&mut segments, DiffKind::Insert, token);
        }
    }
    for token in &left[left.len() - suffix..] {
        push_diff_segment(&mut segments, DiffKind::Equal, token);
    }
    segments
}

pub(crate) fn build_proposal_diff(before: &str, after: &str) -> ProposalDiffDisplay {
    let segments = word_diff(before, after);
    let mut source = String::new();
    let mut highlights = Vec::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    for segment in segments {
        let start = source.len();
        source.push_str(&segment.text);
        let end = source.len();
        match segment.kind {
            DiffKind::Equal => {}
            DiffKind::Insert => {
                added = added.saturating_add(segment.text.chars().count());
                highlights.push(SourceHighlight::new(start..end, SourceHighlightTone::Added));
            }
            DiffKind::Delete => {
                removed = removed.saturating_add(segment.text.chars().count());
                highlights.push(SourceHighlight::new(
                    start..end,
                    SourceHighlightTone::Removed,
                ));
            }
        }
    }
    ProposalDiffDisplay {
        source,
        highlights,
        added,
        removed,
    }
}

pub(crate) fn diff_change_summary(display: &ProposalDiffDisplay) -> SharedString {
    SharedString::from(
        t!(
            "prompt_help.diff.summary",
            added = crate::format::integer(display.added as i64),
            removed = crate::format::integer(display.removed as i64)
        )
        .into_owned(),
    )
}

pub(crate) fn intent_from_key(key: &str) -> app::PromptHelpIntent {
    match key {
        "write_fully" => app::PromptHelpIntent::WriteFully,
        "add_detail" => app::PromptHelpIntent::AddDetail,
        "more_cinematic" => app::PromptHelpIntent::MoreCinematic,
        "shorter" => app::PromptHelpIntent::Shorter,
        "change_scene" => app::PromptHelpIntent::ChangeScene,
        "match_neighbors" => app::PromptHelpIntent::MatchNeighbors,
        "refine" => app::PromptHelpIntent::Refine,
        _ => app::PromptHelpIntent::Refine,
    }
}

fn intent_label(key: &str) -> SharedString {
    SharedString::from(match key {
        "write_fully" => t!("prompt_help.chip.write_fully").into_owned(),
        "add_detail" => t!("prompt_help.chip.add_detail").into_owned(),
        "more_cinematic" => t!("prompt_help.chip.more_cinematic").into_owned(),
        "shorter" => t!("prompt_help.chip.shorter").into_owned(),
        "change_scene" => t!("prompt_help.chip.change_scene").into_owned(),
        "match_neighbors" => t!("prompt_help.chip.match_neighbors").into_owned(),
        _ => t!("prompt_help.chip.refine").into_owned(),
    })
}

pub(crate) fn proposal_status_label(status: app::PromptProposalStatus) -> SharedString {
    SharedString::from(match status {
        app::PromptProposalStatus::Pending => t!("prompt_help.status.proposing").into_owned(),
        app::PromptProposalStatus::Valid => t!("prompt_help.status.proposed").into_owned(),
        app::PromptProposalStatus::Invalid => t!("prompt_help.status.invalid").into_owned(),
        app::PromptProposalStatus::Accepted => t!("prompt_help.status.accepted").into_owned(),
        app::PromptProposalStatus::Discarded => t!("prompt_help.status.discarded").into_owned(),
        app::PromptProposalStatus::Superseded => t!("prompt_help.status.superseded").into_owned(),
    })
}

fn localized_proposal_diagnostic(diagnostic: &app::PromptProposalDiagnostic) -> SharedString {
    let code = diagnostic.code().to_owned();
    let semantic_key = diagnostic_key(&code);
    let semantic_probe = t!(&semantic_key).into_owned();
    if semantic_probe != semantic_key && !semantic_probe.contains("translation missing") {
        return SharedString::from(format_diagnostic_parts(
            &code,
            diagnostic.field(),
            None,
            None,
            diagnostic.expected(),
        ));
    }
    let error_key = format!("error.{code}");
    let error_probe = t!(&error_key).into_owned();
    if error_probe != error_key && !error_probe.contains("translation missing") {
        return SharedString::from(crate::i18n::localize_code(&code, &serde_json::Map::new()));
    }
    SharedString::from(diagnostic.message().to_owned())
}

pub(crate) fn proposal_diagnostics(
    diagnostics: &[app::PromptProposalDiagnostic],
) -> Vec<SharedString> {
    diagnostics
        .iter()
        .map(localized_proposal_diagnostic)
        .collect()
}

pub(crate) fn proposal_actionable(status: app::PromptProposalStatus) -> bool {
    matches!(
        status,
        app::PromptProposalStatus::Pending
            | app::PromptProposalStatus::Valid
            | app::PromptProposalStatus::Invalid
    )
}

pub(crate) fn proposal_summary(proposal: &app::PromptProposal) -> Option<String> {
    proposal
        .summary()
        .map(str::trim)
        .filter(|summary| !summary.is_empty())
        .map(str::to_owned)
}

pub(crate) fn prompts_stale(live_prompt: &str, base_prompt: &str) -> bool {
    live_prompt != base_prompt
}

pub(crate) fn proposal_stale(live_prompt: &str, proposal: &app::PromptProposal) -> bool {
    prompts_stale(live_prompt, proposal.base_prompt())
}

pub(crate) fn proposal_node_name(
    snapshot: Option<&SemanticSnapshot>,
    node: &SymbolId,
) -> Option<String> {
    snapshot
        .and_then(|snapshot| snapshot.resolve_row(node.as_str()))
        .map(|row| row.display_name().to_owned())
}

pub(crate) fn live_prompt_for_node(
    app_state: &AppState,
    snapshot: Option<&SemanticSnapshot>,
    node: &SymbolId,
) -> String {
    app_state
        .prompt_draft(node)
        .map(str::to_owned)
        .or_else(|| {
            snapshot
                .and_then(|snapshot| snapshot.resolve_row(node.as_str()))
                .and_then(|row| row.generation_prompt())
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

pub(crate) fn node_locked(app_state: &AppState, node: &SymbolId) -> bool {
    app_state
        .semantic_snapshot()
        .and_then(|snapshot| {
            snapshot
                .resolve_row(node.as_str())
                .map(|row| row.generation_locked())
        })
        .unwrap_or(false)
}

pub(crate) fn node_missing(app_state: &AppState, node: &SymbolId) -> bool {
    app_state
        .semantic_snapshot()
        .is_some_and(|snapshot| snapshot.resolve_row(node.as_str()).is_none())
}

pub(crate) fn composer_models(
    choices: Vec<app::TextModelChoice>,
) -> Vec<crate::agent::composer::ComposerModel> {
    choices
        .into_iter()
        .map(|choice| {
            crate::agent::composer::ComposerModel::new(
                choice.label().to_owned(),
                choice.selection().clone(),
                choice.thinking_levels().to_vec(),
            )
        })
        .collect()
}

pub(crate) fn preferred_agent_model(prefs: &UiPreferences) -> Option<(String, String)> {
    prefs
        .agent_model()
        .map(|(provider_id, model_id)| (provider_id.to_owned(), model_id.to_owned()))
}

pub(crate) fn preferred_thinking_level(
    prefs: &UiPreferences,
    preferred: Option<&(String, String)>,
) -> Option<app::ThinkingLevel> {
    let key = preferred
        .map(|(provider_id, model_id)| agent_model_key(provider_id, model_id))
        .unwrap_or_else(|| AGENT_DEFAULT_MODEL_KEY.to_owned());
    prefs.agent_thinking_level(&key).unwrap_or(None)
}

pub(crate) async fn resolve_agent_selection(
    handle: &app::AppHandle,
    preferred: Option<(String, String)>,
    thinking_level: Option<app::ThinkingLevel>,
) -> Result<Option<app::ModelSelection>, app::AppError> {
    let choices = handle.text_model_choices().await?;
    let choice = preferred
        .as_ref()
        .and_then(|(provider_id, model_id)| {
            choices.iter().find(|choice| {
                choice.selection().provider_id == *provider_id
                    && choice.selection().model_id == *model_id
            })
        })
        .or_else(|| choices.first());
    Ok(choice.map(|choice| {
        let mut selection = choice.selection().clone();
        if let Some(level) = thinking_level.filter(|level| choice.thinking_levels().contains(level))
        {
            selection.thinking_level = Some(level);
        } else if !choice.thinking_levels().contains(&app::ThinkingLevel::Off) {
            selection.thinking_level = None;
        } else if let Some(level) = selection.thinking_level
            && !choice.thinking_levels().contains(&level)
        {
            selection.thinking_level = None;
        }
        selection
    }))
}

fn render_compact_diff(
    display: &ProposalDiffDisplay,
    max_lines: usize,
    id_prefix: &str,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let metrics = theme.style.typography(TypographyRole::Code, size);
    let font_size = scaled(metrics.size, cx);
    let line_height = scaled(metrics.line_height, cx);
    let code_font = Font {
        weight: metrics.weight,
        ..font(metrics.family)
    };
    let source = display.source.as_str();
    let added_bg = theme.surface_tint(theme.colors.status.success);
    let removed_bg = theme.surface_tint(theme.colors.status.danger);
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    for line in source.split_inclusive('\n') {
        lines.push(line_start..line_start + line.len());
        line_start += line.len();
    }
    if source.is_empty() {
        lines.push(0..0);
    }
    let truncated = lines.len() > max_lines;
    let visible = lines.into_iter().take(max_lines);
    let mut column = v_flex().w_full().min_w_0().gap_1();
    for (line_index, range) in visible.enumerate() {
        let line_end =
            if range.end > range.start && source.as_bytes().get(range.end - 1) == Some(&b'\n') {
                range.end - 1
            } else {
                range.end
            };
        let content_range = range.start..line_end.max(range.start);
        let content = source.get(content_range.clone()).unwrap_or_default();
        let mut runs: Vec<TextRun> = Vec::new();
        let mut cursor = content_range.start;
        let mut highlights = display
            .highlights
            .iter()
            .filter(|highlight| {
                highlight.range.start < content_range.end
                    && highlight.range.end > content_range.start
            })
            .peekable();
        while cursor < content_range.end {
            let Some(highlight) = highlights.peek() else {
                let len = content_range.end.saturating_sub(cursor);
                if len > 0 {
                    runs.push(TextRun {
                        len,
                        font: code_font.clone(),
                        color: theme.colors.text.primary,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
                break;
            };
            let highlight_start = highlight.range.start.max(content_range.start).max(cursor);
            if cursor < highlight_start {
                let len = highlight_start.saturating_sub(cursor);
                if len > 0 {
                    runs.push(TextRun {
                        len,
                        font: code_font.clone(),
                        color: theme.colors.text.primary,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
            }
            let highlight_end = highlight.range.end.min(content_range.end).max(cursor);
            if highlight_start < highlight_end {
                let len = highlight_end.saturating_sub(highlight_start);
                let background = match highlight.tone {
                    SourceHighlightTone::Added => added_bg,
                    SourceHighlightTone::Removed => removed_bg,
                    _ => added_bg,
                };
                runs.push(TextRun {
                    len,
                    font: code_font.clone(),
                    color: theme.colors.text.primary,
                    background_color: Some(background),
                    underline: None,
                    strikethrough: None,
                });
            }
            cursor = highlight_end.max(cursor);
            highlights.next();
        }
        let element = CachedStyledText::new(
            ElementId::Name(format!("prompt-proposal-diff-{id_prefix}-{line_index}").into()),
            SharedString::from(content.to_owned()),
            runs,
            font_size,
            line_height,
        );
        let element = match selection {
            Some(selection) => element.with_selection(selection),
            None => element,
        };
        column = column.child(div().w_full().min_w_0().child(element));
    }
    if truncated {
        let more = styled_plain_text(
            ElementId::Name(format!("prompt-proposal-diff-more-{id_prefix}").into()),
            SharedString::from(t!("prompt_help.diff.more_lines").into_owned()),
            TypographyRole::Caption,
            theme.colors.text.muted,
            selection,
            cx,
        );
        column = column.child(div().w_full().min_w_0().child(more));
    }
    column.into_any_element()
}

#[derive(Clone)]
pub(crate) enum PromptHelpBarEvent {
    DiffChanged {
        display: Option<ProposalDiffDisplay>,
        focus_live_editor: bool,
    },
    Accepted {
        node: SymbolId,
        prompt: String,
    },
    OpenInAssistant {
        session: app::SessionFile,
        node: String,
    },
    CloseRequested,
}

#[derive(Clone)]
struct BarTurn {
    user: bool,
    text: String,
    mention_labels: Vec<String>,
    streaming: bool,
}

#[derive(Clone)]
struct LastPromptTurn {
    content: String,
    mentions: Vec<PendingMention>,
    intent_key: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionRetry {
    Connect,
    Accept,
    Discard,
    Send,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BarMentionContext {
    Trigger(AtTrigger),
    Completion(Range<usize>),
}

pub(crate) struct PromptHelpBar {
    app_state: Entity<AppState>,
    prefs: Option<Entity<UiPreferences>>,
    node: SymbolId,
    scope: app::SymbolScope,
    node_name: String,
    session: Option<app::SessionHandle>,
    session_file: Option<app::SessionFile>,
    snapshot: Option<app::SessionSnapshot>,
    proposals: Vec<app::PromptProposal>,
    turns: Vec<BarTurn>,
    live_prompt: String,
    input: Option<Entity<RichTextEditor>>,
    input_height: Option<Pixels>,
    input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    input_scroll: ScrollHandle,
    turn_scroll: ScrollHandle,
    mention: MentionState,
    mention_context: Option<BarMentionContext>,
    pending_mentions: Vec<PendingMention>,
    templates: Vec<app::TemplateEntry>,
    canvas: Option<Arc<app::CanvasDocument>>,
    pending_intent: Option<&'static str>,
    running: bool,
    stopping: bool,
    sending: bool,
    stopped: bool,
    opening: bool,
    run_id: Option<app::RunId>,
    run_task: Option<app::TaskHandle<app::AgentOutput>>,
    run_error: Option<app::AppError>,
    action_error: Option<SharedString>,
    action_retry: Option<ActionRetry>,
    last_turn: Option<LastPromptTurn>,
    superseded_call_id: Option<String>,
    model_available: Option<bool>,
    accept_busy: bool,
    discard_busy: bool,
    show_diff: bool,
    last_active_proposal: Option<String>,
    active_assistant_turn: Option<usize>,
    generation: u64,
    stop_generation: u64,
    finished_turn: bool,
    dispatch_serial: u64,
    _input_subscription: Option<Subscription>,
    _input_observation: Option<Subscription>,
    _app_state_observation: Subscription,
}

impl EventEmitter<PromptHelpBarEvent> for PromptHelpBar {}

impl PromptHelpBar {
    #[expect(
        clippy::too_many_arguments,
        reason = "the inline bar receives its node, live state and canvas explicitly"
    )]
    pub(crate) fn new(
        app_state: Entity<AppState>,
        prefs: Option<Entity<UiPreferences>>,
        node: SymbolId,
        scope: app::SymbolScope,
        node_name: String,
        live_prompt: String,
        canvas: Option<Arc<app::CanvasDocument>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input_scroll = ScrollHandle::new();
        let input = match RichTextEditor::open("", window, cx) {
            Ok(editor) => {
                editor.update(cx, |editor, cx| {
                    editor.set_content_sized(true, cx);
                    editor.set_paragraph_gap(rems(0.), cx);
                    editor.set_caret_scroll_handle(input_scroll.clone());
                });
                Some(editor)
            }
            Err(error) => {
                logging::warn!(reason = ?error, "prompt help editor unavailable");
                None
            }
        };
        let input_subscription = input.as_ref().map(|input| {
            cx.subscribe_in(
                input,
                window,
                |_bar, editor, event: &EditorEvent, window, cx| match event {
                    EditorEvent::Changed => {
                        let bar_weak = cx.weak_entity();
                        cx.defer(move |cx| {
                            if let Some(bar) = bar_weak.upgrade() {
                                bar.update(cx, |bar, cx| {
                                    bar.refresh_references(cx);
                                    bar.refresh_mention(cx);
                                    cx.notify();
                                });
                            }
                        });
                    }
                    EditorEvent::ReferenceActivated(_) | EditorEvent::ReferenceJumpRequested(_) => {
                    }
                    EditorEvent::PasteRequested { text, .. } => {
                        if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                            let editor = editor.clone();
                            let text = text.clone();
                            window.defer(cx, move |window, cx| {
                                if let Err(error) = editor.update(cx, |editor, cx| {
                                    editor.insert_pasted_text(&text, window, cx)
                                }) {
                                    logging::warn!(reason = ?error, "prompt help paste refused");
                                }
                            });
                        }
                    }
                    EditorEvent::LinkActivated(_) | EditorEvent::ImageRequested(_) => {}
                    _ => {}
                },
            )
        });
        let input_observation = input
            .as_ref()
            .map(|input| cx.observe(input, |_, _, cx| cx.notify()));
        let app_state_observation = cx.observe(&app_state, |_, _, cx| cx.notify());
        let mut bar = Self {
            app_state,
            prefs,
            node,
            scope,
            node_name,
            session: None,
            session_file: None,
            snapshot: None,
            proposals: Vec::new(),
            turns: Vec::new(),
            live_prompt,
            input,
            input_height: None,
            input_bounds: Rc::new(Cell::new(None)),
            input_scroll,
            turn_scroll: ScrollHandle::new(),
            mention: MentionState::default(),
            mention_context: None,
            pending_mentions: Vec::new(),
            templates: Vec::new(),
            canvas,
            pending_intent: None,
            running: false,
            stopping: false,
            sending: false,
            stopped: false,
            opening: false,
            run_id: None,
            run_task: None,
            run_error: None,
            action_error: None,
            action_retry: None,
            last_turn: None,
            superseded_call_id: None,
            model_available: None,
            accept_busy: false,
            discard_busy: false,
            show_diff: false,
            last_active_proposal: None,
            active_assistant_turn: None,
            generation: 1,
            stop_generation: 0,
            finished_turn: false,
            dispatch_serial: 0,
            _input_subscription: input_subscription,
            _input_observation: input_observation,
            _app_state_observation: app_state_observation,
        };
        bar.refresh_references(cx);
        if let Some(input) = bar.input.clone() {
            let caret_bounds = input.read(cx).tracked_caret_bounds();
            let weak = cx.weak_entity();
            caret_bounds.on_change(move |cx| {
                if let Some(bar) = weak.upgrade()
                    && bar.read(cx).mention.is_active()
                {
                    cx.notify(bar.entity_id());
                }
            });
        }
        bar
    }

    pub(crate) fn connect(&mut self, cx: &mut Context<Self>) {
        if self.opening || self.session.is_some() {
            return;
        }
        self.opening = true;
        let generation = self.generation;
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        cx.spawn(async move |this, cx| {
            let opened = handle.open_prompt_help_session(node.clone()).await;
            let session = match opened {
                Ok(session) => session,
                Err(error) => {
                    let message = crate::i18n::localize_error(&error).message;
                    let retryable = !matches!(
                        error.code().as_str(),
                        "app.prompt_help_target_locked" | "app.prompt_help_target_missing"
                    );
                    if let Err(update) = this.update(cx, |bar, cx| {
                        if bar.generation != generation {
                            return;
                        }
                        bar.opening = false;
                        bar.action_error = Some(SharedString::from(message));
                        bar.action_retry = retryable.then_some(ActionRetry::Connect);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "prompt help bar released before open error");
                    }
                    return;
                }
            };
            let file = session.file().clone();
            let subscribed = handle.subscribe_agent_session(&session).await;
            let (snapshot, mut events) = match subscribed {
                Ok(value) => value,
                Err(error) => {
                    let message = crate::i18n::localize_error(&error).message;
                    let retryable = !matches!(
                        error.code().as_str(),
                        "app.prompt_help_target_locked" | "app.prompt_help_target_missing"
                    );
                    if let Err(update) = this.update(cx, |bar, cx| {
                        if bar.generation != generation {
                            return;
                        }
                        bar.opening = false;
                        bar.action_error = Some(SharedString::from(message));
                        bar.action_retry = retryable.then_some(ActionRetry::Connect);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "prompt help bar released before subscribe error");
                    }
                    return;
                }
            };
            if let Err(update) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                bar.session = Some(session.clone());
                bar.session_file = Some(file.clone());
                bar.opening = false;
                bar.apply_snapshot(snapshot, cx);
            }) {
                logging::warn!(reason = ?update, "prompt help bar released before snapshot");
                return;
            }
            while let Some(delivery) = events.next().await {
                let mut resync = false;
                match delivery {
                    app::SessionDelivery::Event { event, .. } => {
                        let mut done = false;
                        let mut refresh_proposals = false;
                        let update = this.update(cx, |bar, cx| {
                            if bar.generation != generation {
                                return;
                            }
                            match event {
                                app::AgentEvent::Session { run_id, .. } => {
                                    bar.run_id = Some(run_id);
                                    bar.running = true;
                                    bar.stopping = false;
                                    bar.stopped = false;
                                    bar.run_error = None;
                                    bar.active_assistant_turn = None;
                                }
                                app::AgentEvent::UserMessage(view) => {
                                    bar.turns.push(BarTurn {
                                        user: true,
                                        text: view.content.clone(),
                                        mention_labels: view
                                            .mentions
                                            .iter()
                                            .map(|mention| mention.label.clone())
                                            .collect(),
                                        streaming: false,
                                    });
                                    bar.active_assistant_turn = None;
                                    bar.scroll_turns();
                                }
                                app::AgentEvent::Text {
                                    delta,
                                    content,
                                    done: text_done,
                                    ..
                                } => {
                                    let index = match bar.active_assistant_turn {
                                        Some(index) if index < bar.turns.len() => index,
                                        _ => {
                                            bar.turns.push(BarTurn {
                                                user: false,
                                                text: String::new(),
                                                mention_labels: Vec::new(),
                                                streaming: true,
                                            });
                                            let index = bar.turns.len().saturating_sub(1);
                                            bar.active_assistant_turn = Some(index);
                                            index
                                        }
                                    };
                                    if let Some(turn) = bar.turns.get_mut(index) {
                                        if let Some(delta) = delta {
                                            turn.text.push_str(&delta);
                                        }
                                        if text_done
                                            && let Some(content) = content
                                            && turn.text.is_empty()
                                        {
                                            turn.text.push_str(&content);
                                        }
                                        turn.streaming = !text_done;
                                    }
                                    if text_done {
                                        bar.active_assistant_turn = None;
                                    }
                                    bar.scroll_turns();
                                }
                                app::AgentEvent::Tool { call, .. } => {
                                    if call.name == "propose_prompt"
                                        && !matches!(call.status, app::ToolStatus::Running)
                                    {
                                        refresh_proposals = true;
                                    }
                                }
                                app::AgentEvent::Error { error } => {
                                    bar.run_error = Some(error);
                                }
                                app::AgentEvent::PromptDecision(_) => {
                                    refresh_proposals = true;
                                }
                                app::AgentEvent::Done { run_id, outcome } => {
                                    if bar
                                        .run_id
                                        .as_ref()
                                        .is_some_and(|current| current != &run_id)
                                    {
                                        return;
                                    }
                                    bar.finished_turn = true;
                                    bar.running = false;
                                    bar.stopping = false;
                                    bar.run_task = None;
                                    bar.run_id = None;
                                    bar.active_assistant_turn = None;
                                    match outcome {
                                        app::RunOutcome::Cancelled => {
                                            bar.stopped = true;
                                        }
                                        app::RunOutcome::Failed(error)
                                        | app::RunOutcome::Limited(error)
                                        | app::RunOutcome::ResultUnknown(error) => {
                                            bar.run_error = Some(error.into());
                                        }
                                        app::RunOutcome::Completed
                                        | app::RunOutcome::Interrupted => {}
                                        _ => {}
                                    }
                                    done = true;
                                    refresh_proposals = true;
                                }
                                _ => {}
                            }
                            cx.notify();
                        });
                        if let Err(error) = update {
                            logging::warn!(reason = ?error, "prompt help bar released before event");
                            return;
                        }
                        if done || refresh_proposals {
                            if let Err(error) = this.update(cx, |bar, cx| {
                                if bar.generation != generation {
                                    return;
                                }
                                if done {
                                    bar.refresh_session(cx);
                                } else {
                                    bar.refresh_proposals(cx);
                                }
                            }) {
                                logging::warn!(reason = ?error, "prompt help bar released before refresh");
                            }
                        }
                    }
                    app::SessionDelivery::ResyncRequired => {
                        match handle.subscribe_agent_session(&session).await {
                            Ok((snapshot, next_events)) => {
                                events = next_events;
                                let still_current = match this.update(cx, |bar, cx| {
                                    if bar.generation != generation {
                                        return false;
                                    }
                                    bar.apply_snapshot(snapshot, cx);
                                    true
                                }) {
                                    Ok(current) => current,
                                    Err(error) => {
                                        logging::warn!(
                                            reason = ?error,
                                            "prompt help bar released before resync"
                                        );
                                        false
                                    }
                                };
                                if !still_current {
                                    resync = true;
                                }
                            }
                            Err(error) => {
                                logging::warn!(
                                    error.code = error.code().as_str(),
                                    "prompt help bar resync resubscribe failed"
                                );
                                resync = true;
                                if let Err(update) = this.update(cx, |bar, cx| {
                                    if bar.generation != generation {
                                        return;
                                    }
                                    bar.session = None;
                                    bar.session_file = None;
                                    bar.action_error = Some(SharedString::from(
                                        crate::i18n::localize_error(&error).message,
                                    ));
                                    bar.action_retry = Some(ActionRetry::Connect);
                                    cx.notify();
                                }) {
                                    logging::warn!(
                                        reason = ?update,
                                        "prompt help bar released before resync error"
                                    );
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if resync {
                    break;
                }
            }
        })
        .detach();
        self.load_templates(cx);
        self.load_model_availability(cx);
    }

    fn load_templates(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let templates = match handle.list_templates().await {
                Ok(templates) => templates,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "prompt help bar failed to load templates"
                    );
                    return;
                }
            };
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                bar.templates = templates;
                bar.refresh_mention(cx);
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before templates");
            }
        })
        .detach();
    }

    fn load_model_availability(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let available = match handle.text_model_choices().await {
                Ok(choices) => !choices.is_empty(),
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "prompt help bar failed to load model availability"
                    );
                    return;
                }
            };
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                bar.model_available = Some(available);
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before models");
            }
        })
        .detach();
    }

    pub(crate) fn refresh_session(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = handle.subscribe_agent_session(&session).await;
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                match result {
                    Ok((snapshot, _stream)) => {
                        bar.apply_snapshot(snapshot, cx);
                    }
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "prompt help bar failed to refresh session"
                        );
                        bar.action_error = Some(SharedString::from(
                            crate::i18n::localize_error(&error).message,
                        ));
                        bar.action_retry = Some(ActionRetry::Connect);
                        cx.notify();
                    }
                }
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before snapshot refresh");
            }
        })
        .detach();
    }

    fn apply_snapshot(&mut self, snapshot: app::SessionSnapshot, cx: &mut Context<Self>) {
        self.action_error = None;
        self.action_retry = None;
        self.running = snapshot.running;
        if !snapshot.running {
            self.stopping = false;
        }
        self.run_id = snapshot.run_id.clone();
        self.session_file = Some(snapshot.file.clone());
        self.superseded_call_id = None;
        let proposals = app::AppHandle::prompt_proposals_from_snapshot(&snapshot, &self.node);
        self.turns = self.turns_from_snapshot(&snapshot);
        self.active_assistant_turn = self.turns.iter().rposition(|turn| turn.streaming);
        self.snapshot = Some(snapshot);
        self.scroll_turns();
        self.apply_proposals(proposals, cx);
    }

    fn apply_proposals(&mut self, proposals: Vec<app::PromptProposal>, cx: &mut Context<Self>) {
        self.proposals = proposals;
        let latest_id = self
            .proposals
            .last()
            .map(|proposal| proposal.call_id().to_owned());
        if latest_id != self.last_active_proposal {
            self.last_active_proposal = latest_id;
            self.show_diff = self.proposals.last().is_some_and(|proposal| {
                matches!(proposal.status(), app::PromptProposalStatus::Valid)
            });
        }
        self.emit_diff(cx, false);
        cx.notify();
    }

    fn refresh_proposals(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = handle.prompt_help_proposals(&session, &node).await;
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                match result {
                    Ok(proposals) => {
                        bar.apply_proposals(proposals, cx);
                    }
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "prompt help bar failed to refresh proposals"
                        );
                        bar.action_error = Some(SharedString::from(
                            crate::i18n::localize_error(&error).message,
                        ));
                        cx.notify();
                    }
                }
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before proposals");
            }
        })
        .detach();
    }

    fn turns_from_snapshot(&self, snapshot: &app::SessionSnapshot) -> Vec<BarTurn> {
        let mut turns = Vec::new();
        for message in &snapshot.messages {
            match message.role {
                app::SessionMessageRole::User => {
                    turns.push(BarTurn {
                        user: true,
                        text: message.content.clone(),
                        mention_labels: message
                            .mentions
                            .iter()
                            .map(|mention| mention.label.clone())
                            .collect(),
                        streaming: false,
                    });
                }
                app::SessionMessageRole::Assistant => {
                    let mut text = String::new();
                    for part in &message.parts {
                        if let app::MessagePart::Text { content, .. } = part {
                            text.push_str(content);
                        }
                    }
                    if !text.is_empty() {
                        turns.push(BarTurn {
                            user: false,
                            text,
                            mention_labels: Vec::new(),
                            streaming: message.streaming,
                        });
                    }
                }
                app::SessionMessageRole::PluginContext => {}
            }
        }
        turns
    }

    fn scroll_turns(&mut self) {
        if !self.turns.is_empty() {
            self.turn_scroll
                .scroll_to_item(self.turns.len().saturating_sub(1));
        }
    }

    pub(crate) fn set_live_prompt(&mut self, live_prompt: String, cx: &mut Context<Self>) {
        if self.live_prompt == live_prompt {
            return;
        }
        self.live_prompt = live_prompt;
        self.emit_diff(cx, false);
        cx.notify();
    }

    pub(crate) fn set_canvas(
        &mut self,
        canvas: Option<Arc<app::CanvasDocument>>,
        cx: &mut Context<Self>,
    ) {
        let unchanged = match (&self.canvas, &canvas) {
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.canvas = canvas;
        self.refresh_references(cx);
        self.refresh_mention(cx);
        cx.notify();
    }

    pub(crate) fn effective_proposal_status(&self) -> Option<app::PromptProposalStatus> {
        let proposal = self.proposals.last()?;
        if self.superseded_call_id.as_deref() == Some(proposal.call_id()) {
            return Some(app::PromptProposalStatus::Superseded);
        }
        let status = proposal.status();
        proposal_actionable(status).then_some(status)
    }

    pub(crate) fn active_proposal(&self) -> Option<&app::PromptProposal> {
        let proposal = self.proposals.last()?;
        if self.superseded_call_id.as_deref() == Some(proposal.call_id()) {
            return None;
        }
        proposal_actionable(proposal.status()).then_some(proposal)
    }

    pub(crate) fn proposal_stale(&self) -> bool {
        self.active_proposal().is_some_and(|proposal| {
            matches!(proposal.status(), app::PromptProposalStatus::Valid)
                && proposal_stale(&self.live_prompt, proposal)
        })
    }

    pub(crate) fn diff_visible(&self) -> bool {
        self.show_diff
            && self.active_proposal().is_some_and(|proposal| {
                matches!(proposal.status(), app::PromptProposalStatus::Valid)
            })
    }

    pub(crate) fn proposal_diff_display(&self) -> Option<ProposalDiffDisplay> {
        if !self.diff_visible() {
            return None;
        }
        let proposal = self.active_proposal()?;
        let before = if proposal_stale(&self.live_prompt, proposal) {
            self.live_prompt.as_str()
        } else {
            proposal.base_prompt()
        };
        Some(build_proposal_diff(before, proposal.proposed_prompt()))
    }

    pub(crate) fn proposal_diagnostics_lines(&self) -> Vec<SharedString> {
        self.active_proposal()
            .map(|proposal| proposal_diagnostics(proposal.diagnostics()))
            .unwrap_or_default()
    }

    pub(crate) fn proposal_summary_text(&self) -> Option<String> {
        self.active_proposal().and_then(proposal_summary)
    }

    pub(crate) fn node_block_reason(&self, cx: &App) -> Option<SharedString> {
        let app_state = self.app_state.read(cx);
        if node_missing(app_state, &self.node) {
            Some(SharedString::from(
                t!("prompt_help.disabled.missing").into_owned(),
            ))
        } else if node_locked(app_state, &self.node) {
            Some(SharedString::from(
                t!("prompt_help.disabled.locked").into_owned(),
            ))
        } else {
            None
        }
    }

    pub(crate) fn accept_enabled(&self, cx: &App) -> bool {
        let Some(proposal) = self.active_proposal() else {
            return false;
        };
        let app_state = self.app_state.read(cx);
        matches!(proposal.status(), app::PromptProposalStatus::Valid)
            && !proposal_stale(&self.live_prompt, proposal)
            && !self.accept_busy
            && !self.discard_busy
            && !self.running
            && !self.stopping
            && !self.sending
            && !self.opening
            && !node_locked(app_state, &self.node)
            && !node_missing(app_state, &self.node)
    }

    pub(crate) fn accept_disabled_reason(&self, cx: &App) -> Option<SharedString> {
        if self.accept_enabled(cx) {
            return None;
        }
        let Some(proposal) = self.active_proposal() else {
            return Some(SharedString::from(
                t!("prompt_help.disabled.no_proposal").into_owned(),
            ));
        };
        let app_state = self.app_state.read(cx);
        if matches!(proposal.status(), app::PromptProposalStatus::Pending) {
            return Some(SharedString::from(
                t!("prompt_help.disabled.pending").into_owned(),
            ));
        }
        if !matches!(proposal.status(), app::PromptProposalStatus::Valid) {
            return Some(SharedString::from(
                t!("prompt_help.disabled.invalid").into_owned(),
            ));
        }
        if proposal_stale(&self.live_prompt, proposal) {
            return Some(SharedString::from(
                t!("prompt_help.disabled.stale").into_owned(),
            ));
        }
        if node_locked(app_state, &self.node) {
            return Some(SharedString::from(
                t!("prompt_help.disabled.locked").into_owned(),
            ));
        }
        if node_missing(app_state, &self.node) {
            return Some(SharedString::from(
                t!("prompt_help.disabled.missing").into_owned(),
            ));
        }
        if self.running || self.stopping || self.sending || self.opening {
            return Some(SharedString::from(
                t!("prompt_help.disabled.running").into_owned(),
            ));
        }
        Some(SharedString::from(
            t!("prompt_help.disabled.busy").into_owned(),
        ))
    }

    pub(crate) fn toggle_diff(&mut self, cx: &mut Context<Self>) {
        if self.active_proposal().is_none() {
            return;
        }
        self.show_diff = !self.show_diff;
        let focus_live = !self.show_diff;
        self.emit_diff(cx, focus_live);
        cx.notify();
    }

    pub(crate) fn refine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(window, cx);
        cx.notify();
    }

    fn emit_diff(&mut self, cx: &mut Context<Self>, focus_live_editor: bool) {
        let display = self.proposal_diff_display();
        cx.emit(PromptHelpBarEvent::DiffChanged {
            display,
            focus_live_editor,
        });
    }

    pub(crate) fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(PromptHelpBarEvent::CloseRequested);
    }

    pub(crate) fn open_in_assistant(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.session_file.clone() else {
            return;
        };
        cx.emit(PromptHelpBarEvent::OpenInAssistant {
            session: file,
            node: self.node.as_str().to_owned(),
        });
    }

    pub(crate) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accept_enabled(cx) {
            return;
        }
        let Some(proposal) = self.active_proposal().cloned() else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let origin_epoch = handle.project_epoch().ok();
        let node = self.node.clone();
        let call_id = proposal.call_id().to_owned();
        let proposed_prompt = proposal.proposed_prompt().to_owned();
        let live_prompt = self.live_prompt.clone();
        let generation = self.generation;
        self.accept_busy = true;
        self.action_error = None;
        self.action_retry = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .accept_prompt_help_proposal(&session, node.clone(), call_id, live_prompt)
                .await;
            if let Err(error) = this.update_in(cx, |bar, window, cx| {
                if bar.generation != generation {
                    return;
                }
                bar.accept_busy = false;
                match result {
                    Ok(snapshot) => {
                        bar.apply_snapshot(snapshot, cx);
                        bar.live_prompt = proposed_prompt.clone();
                        cx.emit(PromptHelpBarEvent::Accepted {
                            node: node.clone(),
                            prompt: proposed_prompt.clone(),
                        });
                        let toast = Toast::success(t!("prompt_help.accepted").into_owned());
                        if let Some(undo_epoch) = origin_epoch.clone() {
                            let undo_handle = handle.clone();
                            toast
                                .action(t!("prompt_help.undo"), move |_, cx| {
                                    let handle = undo_handle.clone();
                                    let expected_epoch = undo_epoch.clone();
                                    cx.spawn(async move |cx| {
                                        if handle.project_epoch().ok().as_ref()
                                            != Some(&expected_epoch)
                                        {
                                            return;
                                        }
                                        if let Err(error) = handle.undo_project().await {
                                            cx.update(|cx| {
                                                crate::state::ErrorCenter::report(
                                                    "prompt_help.undo",
                                                    error,
                                                    cx,
                                                );
                                            });
                                        }
                                    })
                                    .detach();
                                })
                                .push(window, cx);
                        } else {
                            toast.push(window, cx);
                        }
                    }
                    Err(error) => {
                        bar.action_error = Some(SharedString::from(
                            crate::i18n::localize_error(&error).message,
                        ));
                        let retryable = !matches!(
                            error.code().as_str(),
                            "app.prompt_help_stale"
                                | "app.prompt_help_proposal_invalid"
                                | "app.prompt_help_proposal_decided"
                                | "app.prompt_help_target_locked"
                                | "app.prompt_help_target_missing"
                                | "project_model.revision_conflict"
                        );
                        bar.action_retry = retryable.then_some(ActionRetry::Accept);
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before accept");
            }
        })
        .detach();
    }

    pub(crate) fn discard(&mut self, cx: &mut Context<Self>) {
        if self.discard_busy || self.accept_busy {
            return;
        }
        let Some(proposal) = self.active_proposal().cloned() else {
            return;
        };
        if matches!(
            proposal.status(),
            app::PromptProposalStatus::Pending
                | app::PromptProposalStatus::Accepted
                | app::PromptProposalStatus::Discarded
                | app::PromptProposalStatus::Superseded
        ) {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        let call_id = proposal.call_id().to_owned();
        let generation = self.generation;
        self.discard_busy = true;
        self.action_error = None;
        self.action_retry = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .discard_prompt_help_proposal(&session, node.clone(), call_id)
                .await;
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.generation != generation {
                    return;
                }
                bar.discard_busy = false;
                match result {
                    Ok(snapshot) => {
                        bar.apply_snapshot(snapshot, cx);
                    }
                    Err(error) => {
                        bar.action_error = Some(SharedString::from(
                            crate::i18n::localize_error(&error).message,
                        ));
                        let retryable = !matches!(
                            error.code().as_str(),
                            "app.prompt_help_proposal_decided" | "app.prompt_help_target_missing"
                        );
                        bar.action_retry = retryable.then_some(ActionRetry::Discard);
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before discard");
            }
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if self.stopping || !self.running {
            return;
        }
        self.stop_generation = self.stop_generation.wrapping_add(1);
        let stop_generation = self.stop_generation;
        self.stopping = true;
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        if let Some(run_id) = self.run_id.clone() {
            let expected_run_id = run_id.clone();
            cx.spawn(async move |this, cx| {
                if let Err(error) = handle.stop_agent_run(run_id).await {
                    if let Err(update) = this.update(cx, |bar, cx| {
                        if bar.generation != generation
                            || !bar.stopping
                            || bar.stop_generation != stop_generation
                            || bar.run_id.as_ref() != Some(&expected_run_id)
                        {
                            return;
                        }
                        if error.code().as_str() == "agent.run_not_found" {
                            bar.running = false;
                            bar.stopping = false;
                            bar.stopped = true;
                        } else {
                            bar.stopping = false;
                            bar.action_error = Some(SharedString::from(
                                crate::i18n::localize_error(&error).message,
                            ));
                        }
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "prompt help bar released before stop error");
                    }
                }
            })
            .detach();
        } else if let Some(run) = self.run_task.take() {
            run.cancel();
        } else {
            self.stopping = false;
            self.running = false;
            self.stopped = true;
            self.refresh_session(cx);
        }
        cx.notify();
    }

    fn input_text(&self, cx: &App) -> String {
        self.input
            .as_ref()
            .map(|input| input.read(cx).source_text().to_owned())
            .unwrap_or_default()
    }

    fn has_input_text(&self, cx: &App) -> bool {
        has_real_input(&self.input_text(cx), &self.pending_mentions)
    }

    fn remove_pending_mention(&mut self, key: &str, cx: &mut Context<Self>) {
        let before = self.pending_mentions.len();
        self.pending_mentions.retain(|item| item.key != key);
        if self.pending_mentions.len() != before {
            cx.notify();
        }
    }

    fn dismiss_mention(&mut self) {
        self.mention.clear();
        self.mention_context = None;
    }

    fn refresh_references(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let sources = reference_addresses(input.read(cx).source_text());
        let scope = self.mention_scope();
        let canvas = self.canvas_for_scope(&scope);
        let catalog = snapshot
            .as_ref()
            .map(|snapshot| reference_catalog_in_scope(snapshot.core(), &scope, &sources, canvas))
            .unwrap_or_default();
        let project_id = snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id().to_owned());
        input.update(cx, |input, cx| {
            input.set_reference_project(project_id);
            input.set_references(catalog, cx);
        });
    }

    fn mention_scope(&self) -> app::SymbolScope {
        self.scope.clone()
    }

    fn canvas_for_scope(&self, scope: &app::SymbolScope) -> Option<&app::CanvasDocument> {
        match scope {
            app::SymbolScope::Canvas(canvas) => self
                .canvas
                .as_deref()
                .filter(|document| document.id() == canvas.as_str()),
            _ => None,
        }
    }

    fn current_mention_context(&self, cx: &App) -> Option<BarMentionContext> {
        let input = self.input.as_ref()?;
        let caret = input.read(cx).caret_source()?;
        if caret.in_code() {
            return None;
        }
        if let Some(trigger) = parse_at_trigger(caret.text(), caret.offset()) {
            return match trigger.kind {
                AtTriggerKind::Templates | AtTriggerKind::Unified => {
                    Some(BarMentionContext::Trigger(trigger))
                }
                AtTriggerKind::Canvas | AtTriggerKind::Assets => None,
            };
        }
        let snapshot = self.app_state.read(cx).semantic_snapshot()?;
        let recency = crate::design::recent_mentions(snapshot.project_id());
        let scope = self.mention_scope();
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        let generation_kind = snapshot
            .core()
            .row_in_scope(&scope, self.node.as_str())
            .and_then(|row| row.generation_kind());
        let candidates = if generation_kind == Some(GenerationKind::Text) {
            result.candidates().to_vec()
        } else {
            without_document_references(result.candidates().to_vec())
        };
        if candidates.is_empty() {
            return None;
        }
        Some(BarMentionContext::Completion(result.range().clone()))
    }

    fn mention_is_current(&self, cx: &App) -> bool {
        match &self.mention_context {
            Some(context) => self.current_mention_context(cx).as_ref() == Some(context),
            None => true,
        }
    }

    fn refresh_mention(&mut self, cx: &mut Context<Self>) {
        let mention_scope = self.mention_scope();
        let documents_allowed = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(&mention_scope, self.node.as_str())
                    .and_then(|row| row.generation_kind())
            })
            == Some(GenerationKind::Text);
        let Some(input) = self.input.clone() else {
            self.dismiss_mention();
            cx.notify();
            return;
        };
        let Some(caret) = input.read(cx).caret_source() else {
            self.dismiss_mention();
            cx.notify();
            return;
        };
        if caret.in_code() {
            self.dismiss_mention();
            cx.notify();
            return;
        }
        if let Some(trigger) = parse_at_trigger(caret.text(), caret.offset()) {
            match trigger.kind {
                AtTriggerKind::Templates => {
                    let candidates = matches_template(&self.templates, &trigger.query);
                    if candidates.is_empty() {
                        self.dismiss_mention();
                    } else {
                        self.mention.refresh_with_breadcrumb(
                            candidates,
                            trigger.range.clone(),
                            Some(scope_breadcrumb(&app::MentionScope::Templates)),
                        );
                        self.mention_context = Some(BarMentionContext::Trigger(trigger));
                    }
                    cx.notify();
                    return;
                }
                AtTriggerKind::Unified => {
                    let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
                    let result = snapshot.as_ref().map(|snapshot| {
                        let recency = crate::design::recent_mentions(snapshot.project_id());
                        completion_with_recency_in_scope(
                            snapshot.core(),
                            &mention_scope,
                            caret.text(),
                            caret.offset(),
                            &recency,
                        )
                    });
                    let mut symbols = result
                        .as_ref()
                        .map(|result| {
                            let candidates = if documents_allowed {
                                result.candidates().to_vec()
                            } else {
                                without_document_references(result.candidates().to_vec())
                            };
                            match snapshot.as_ref() {
                                Some(snapshot) => {
                                    with_description_only(snapshot.core(), candidates)
                                }
                                None => candidates,
                            }
                        })
                        .unwrap_or_default();
                    if !trigger.query.contains('/') && !trigger.query.contains('#') {
                        let canvas_images = canvas_image_candidates(
                            self.canvas_for_scope(&mention_scope),
                            &trigger.query,
                        );
                        if !canvas_images.is_empty() {
                            let mut combined = canvas_images;
                            combined.extend(symbols);
                            symbols = combined;
                        }
                    }
                    let template_matches = matches_template(&self.templates, &trigger.query);
                    let candidates = unified_candidates(
                        MentionSurface::PromptHelp,
                        &symbols,
                        &template_matches,
                        trigger.query.is_empty(),
                    );
                    if candidates.is_empty() {
                        self.dismiss_mention();
                    } else {
                        self.mention.refresh_with_navigation(
                            candidates,
                            trigger.range.clone(),
                            result
                                .as_ref()
                                .and_then(|result| result.breadcrumb().cloned()),
                            result.as_ref().and_then(|result| result.step_back()),
                            result
                                .as_ref()
                                .is_some_and(|result| result.can_step_back_on_left()),
                        );
                        self.mention_context = Some(BarMentionContext::Trigger(trigger));
                    }
                    cx.notify();
                    return;
                }
                AtTriggerKind::Canvas | AtTriggerKind::Assets => {
                    self.dismiss_mention();
                    cx.notify();
                    return;
                }
            }
        }
        self.mention_context = None;
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.mention.clear();
            cx.notify();
            return;
        };
        let recency = crate::design::recent_mentions(snapshot.project_id());
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &mention_scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        let candidates = if documents_allowed {
            result.candidates().to_vec()
        } else {
            without_document_references(result.candidates().to_vec())
        };
        if candidates.is_empty() {
            self.mention.clear();
        } else {
            let mut candidates = with_description_only(snapshot.core(), candidates);
            let context = completion_context(caret.text(), caret.offset());
            if let Some(context) = context.as_ref()
                && !context.body().contains('/')
                && !context.body().contains('#')
            {
                let canvas_images =
                    canvas_image_candidates(self.canvas_for_scope(&mention_scope), context.body());
                if !canvas_images.is_empty() {
                    let mut combined = canvas_images;
                    combined.extend(candidates);
                    candidates = combined;
                }
            }
            let range = context
                .as_ref()
                .map(|context| context.range().clone())
                .unwrap_or_else(|| result.range().clone());
            self.mention.refresh_with_navigation(
                candidates,
                range.clone(),
                result.breadcrumb().cloned(),
                result.step_back(),
                result.can_step_back_on_left(),
            );
            self.mention_context = Some(BarMentionContext::Completion(range));
        }
        cx.notify();
    }

    fn apply_mention_acceptance(
        &mut self,
        acceptance: &crate::design::MentionAcceptance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = apply_mention(&input, acceptance, window, cx) {
            logging::warn!(reason = ?error, "prompt help reference insertion refused");
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    fn accept_selected_mention(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mention_is_current(cx) {
            self.dismiss_mention();
            cx.notify();
            return;
        }
        let Some(input) = self.input.clone() else {
            return;
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let outcome = apply_mention_candidate(
            &mut self.mention,
            &mut self.pending_mentions,
            &input,
            snapshot.as_deref(),
            index,
            true,
            window,
            cx,
        );
        match outcome {
            Some(MentionPickOutcome::Reference) => {
                self.refresh_references(cx);
                self.refresh_mention(cx);
            }
            Some(MentionPickOutcome::Pending) => {
                self.dismiss_mention();
                cx.notify();
            }
            Some(MentionPickOutcome::ScopeChanged) => {
                self.refresh_mention(cx);
            }
            Some(MentionPickOutcome::CanvasFile(_))
            | Some(MentionPickOutcome::AssetDirectory(_)) => {
                self.dismiss_mention();
                cx.notify();
            }
            None => {
                self.dismiss_mention();
                cx.notify();
            }
        }
    }

    fn drill_mention(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = index {
            self.mention.select(index);
        }
        let kind = self
            .mention
            .selected()
            .map(|candidate| candidate.kind().clone());
        match kind {
            Some(MentionCandidateKind::Symbol(_)) => {
                if let Some(acceptance) = self.mention.refinement('/') {
                    self.apply_mention_acceptance(&acceptance, window, cx);
                }
            }
            Some(_) => self.accept_selected_mention(index, window, cx),
            None => {}
        }
    }

    fn step_back_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(acceptance) = self.mention.step_back() {
            self.apply_mention_acceptance(&acceptance, window, cx);
        }
    }

    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .input
            .as_ref()
            .is_some_and(|input| input.read(cx).is_composing())
        {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        if self.mention.is_active() {
            match active_mention_key_action(&mut self.mention, key, shift, window, cx) {
                MentionKeyAction::Consumed => {
                    cx.notify();
                    return true;
                }
                MentionKeyAction::Escape { restore } => {
                    if let Some(restore) = restore
                        && self.mention_is_current(cx)
                    {
                        self.apply_mention_acceptance(&restore, window, cx);
                    }
                    self.dismiss_mention();
                    cx.notify();
                    return true;
                }
                MentionKeyAction::AcceptSelected => {
                    self.accept_selected_mention(None, window, cx);
                    return true;
                }
                MentionKeyAction::Refine(acceptance) | MentionKeyAction::StepBack(acceptance) => {
                    self.apply_mention_acceptance(&acceptance, window, cx);
                    return true;
                }
                MentionKeyAction::Unhandled => {}
            }
        }
        if !self.mention.is_active()
            && let Some(marker) = mention_refinement_marker(key, shift)
            && let Some(input) = self.input.clone()
            && let Some(caret) = input.read(cx).caret_source()
            && !caret.in_code()
            && let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned()
            && let Some(reopened) = reopen_closed_chip_for_refinement_in_scope(
                snapshot.core(),
                &self.mention_scope(),
                caret.text(),
                caret.offset(),
                marker,
            )
        {
            self.mention
                .set_reopen_restore(reopened.restore_start(), reopened.restore_text().to_owned());
            let acceptance = reopened.acceptance().clone();
            self.apply_mention_acceptance(&acceptance, window, cx);
            return true;
        }
        if key == "escape" {
            self.close(cx);
            return true;
        }
        if key != "enter" {
            return false;
        }
        if shift {
            return false;
        }
        if self.pending_intent == Some("change_scene") && !self.has_input_text(cx) {
            return true;
        }
        let empty = !self.has_input_text(cx);
        match crate::agent::composer::enter_action(false, false, empty) {
            crate::agent::composer::EnterAction::Send => {
                self.submit_turn(None, window, cx);
                true
            }
            crate::agent::composer::EnterAction::InsertNewline
            | crate::agent::composer::EnterAction::Ignore => false,
        }
    }

    fn has_neighbor_shots(&self, cx: &App) -> bool {
        matches!(self.scope, app::SymbolScope::Canvas(_))
            && self
                .app_state
                .read(cx)
                .semantic_snapshot()
                .is_some_and(|snapshot| {
                    let shots = snapshot
                        .core()
                        .rows_in_scope(&self.scope)
                        .filter(|row| {
                            row.members().is_empty()
                                && row.generation_kind() == Some(GenerationKind::Video)
                        })
                        .map(|row| row.root())
                        .collect::<Vec<_>>();
                    shots.len() > 1 && shots.contains(&&self.node)
                })
    }

    fn submit_turn(
        &mut self,
        chip: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running || self.stopping || self.sending || self.opening {
            return;
        }
        if let Some(reason) = self.node_block_reason(cx) {
            self.action_error = Some(reason);
            self.action_retry = None;
            cx.notify();
            return;
        }
        if self.model_available == Some(false) {
            self.action_error = Some(SharedString::from(
                t!("prompt_help.error.no_model_action").into_owned(),
            ));
            self.action_retry = None;
            cx.notify();
            return;
        }
        let text = self.input_text(cx);
        let pending_labels = self
            .pending_mentions
            .iter()
            .map(|mention| mention.label.clone())
            .collect::<Vec<_>>();
        let has_mentions = !self.pending_mentions.is_empty();
        let intent_key = match chip {
            Some(key) => key,
            None => self.pending_intent.unwrap_or("refine"),
        };
        if chip.is_none() && text.trim().is_empty() && !has_mentions {
            return;
        }
        let content = if !text.trim().is_empty() {
            outgoing_text(&text, &self.pending_mentions)
        } else if chip.is_some() {
            intent_label(intent_key).to_string()
        } else if !pending_labels.is_empty() {
            pending_labels.join(", ")
        } else {
            return;
        };
        if content.trim().is_empty() {
            return;
        }
        let mentions = self
            .pending_mentions
            .iter()
            .filter(|mention| !mention.is_default())
            .cloned()
            .collect::<Vec<_>>();
        let turn = LastPromptTurn {
            content,
            mentions,
            intent_key,
        };
        self.pending_intent = None;
        self.dispatch_turn(turn, true, window, cx);
    }

    fn retry_last_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(turn) = self.last_turn.clone() else {
            return;
        };
        self.run_error = None;
        self.action_error = None;
        self.action_retry = None;
        self.dispatch_turn(turn, false, window, cx);
    }

    fn retry_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.action_retry.take() else {
            return;
        };
        self.action_error = None;
        match action {
            ActionRetry::Connect => {
                self.opening = false;
                self.session = None;
                self.connect(cx);
            }
            ActionRetry::Accept => self.accept(window, cx),
            ActionRetry::Discard => self.discard(cx),
            ActionRetry::Send => self.retry_last_turn(window, cx),
        }
        cx.notify();
    }

    fn dispatch_turn(
        &mut self,
        turn: LastPromptTurn,
        clear_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running || self.stopping || self.sending || self.opening {
            return;
        }
        if let Some(reason) = self.node_block_reason(cx) {
            self.action_error = Some(reason);
            self.action_retry = None;
            cx.notify();
            return;
        }
        let Some(session) = self.session.clone() else {
            self.action_error = Some(SharedString::from(
                t!("prompt_help.error.session_unavailable").into_owned(),
            ));
            self.action_retry = Some(ActionRetry::Connect);
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let preference = self.prefs.as_ref().map(|prefs| {
            let prefs = prefs.read(cx);
            let preferred = preferred_agent_model(prefs);
            let thinking = preferred_thinking_level(prefs, preferred.as_ref());
            (preferred, thinking)
        });
        let (preferred, thinking) = preference.unwrap_or((None, None));
        let node = self.node.clone();
        let live_prompt = self.live_prompt.clone();
        let generation = self.generation;
        let stop_generation = self.stop_generation;
        let superseded = self
            .active_proposal()
            .filter(|proposal| {
                matches!(
                    proposal.status(),
                    app::PromptProposalStatus::Valid
                        | app::PromptProposalStatus::Invalid
                        | app::PromptProposalStatus::Pending
                )
            })
            .map(|proposal| proposal.call_id().to_owned());
        if let Some(call_id) = superseded {
            self.superseded_call_id = Some(call_id);
            self.emit_diff(cx, false);
        }
        self.sending = true;
        self.finished_turn = false;
        self.dispatch_serial = self.dispatch_serial.wrapping_add(1);
        let dispatch_serial = self.dispatch_serial;
        self.action_error = None;
        self.action_retry = None;
        self.run_error = None;
        self.stopped = false;
        self.last_turn = Some(turn.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let selection = match resolve_agent_selection(&handle, preferred, thinking).await {
                Ok(selection) => selection,
                Err(error) => {
                    let message = crate::i18n::localize_error(&error).message;
                    if let Err(update) = this.update_in(cx, |bar, _window, cx| {
                        if bar.generation != generation || bar.dispatch_serial != dispatch_serial {
                            return;
                        }
                        bar.sending = false;
                        bar.superseded_call_id = None;
                        bar.action_error = Some(SharedString::from(message.clone()));
                        bar.action_retry = Some(ActionRetry::Send);
                        bar.emit_diff(cx, false);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "prompt help bar released before send error");
                    }
                    return;
                }
            };
            let Some(selection) = selection else {
                if let Err(update) = this.update_in(cx, |bar, _window, cx| {
                    if bar.generation != generation || bar.dispatch_serial != dispatch_serial {
                        return;
                    }
                    bar.sending = false;
                    bar.superseded_call_id = None;
                    bar.model_available = Some(false);
                    bar.action_error = Some(SharedString::from(
                        t!("prompt_help.error.no_model_action").into_owned(),
                    ));
                    bar.action_retry = None;
                    bar.emit_diff(cx, false);
                    cx.notify();
                }) {
                    logging::warn!(reason = ?update, "prompt help bar released before model error");
                }
                return;
            };
            let mut resolved = Vec::with_capacity(turn.mentions.len());
            for mention in &turn.mentions {
                if let Some(restored) = mention.restored.clone() {
                    resolved.push(restored);
                    continue;
                }
                let Some(reference) = mention.reference.clone() else {
                    continue;
                };
                match handle.resolve_mention(reference).await {
                    Ok(mention) => resolved.push(mention),
                    Err(error) => {
                        let message = crate::i18n::localize_error(&error).message;
                        if let Err(update) = this.update_in(cx, |bar, _window, cx| {
                            if bar.generation != generation
                                || bar.dispatch_serial != dispatch_serial
                            {
                                return;
                            }
                            bar.sending = false;
                            bar.superseded_call_id = None;
                            bar.action_error = Some(SharedString::from(message.clone()));
                            bar.action_retry = Some(ActionRetry::Send);
                            bar.emit_diff(cx, false);
                            cx.notify();
                        }) {
                            logging::warn!(reason = ?update, "prompt help bar released before mention error");
                        }
                        return;
                    }
                }
            }
            let prompt_turn = app::PromptHelpTurn::new(
                node.clone(),
                live_prompt.clone(),
                intent_from_key(turn.intent_key),
            );
            let message = app::UserMessage::new(turn.content.clone()).with_mentions(resolved);
            let request = app::AgentMessage::new(
                session,
                message,
                app::RunOptions {
                    delivery: None,
                    selection: Some(selection),
                },
            )
            .with_prompt_help(prompt_turn);
            let result = handle.send_agent_message(request).await;
            if let Err(error) = this.update_in(cx, |bar, window, cx| {
                if bar.generation != generation || bar.dispatch_serial != dispatch_serial {
                    if let Ok(run) = result {
                        run.cancel();
                    }
                    return;
                }
                bar.sending = false;
                match result {
                    Ok(run) => {
                        if bar.stop_generation != stop_generation {
                            run.cancel();
                            bar.running = false;
                            bar.stopping = false;
                            bar.stopped = true;
                        } else if bar.finished_turn {
                            run.cancel();
                        } else {
                            bar.run_task = Some(run);
                            bar.running = true;
                            bar.stopping = false;
                            bar.stopped = false;
                            bar.run_error = None;
                            bar.last_turn = Some(turn.clone());
                            if clear_input {
                                if let Some(input) = bar.input.clone() {
                                    if let Err(error) = input.update(cx, |editor, cx| {
                                        editor.set_source_text("", window, cx)
                                    }) {
                                        logging::warn!(reason = ?error, "prompt help input reset refused");
                                    }
                                }
                                bar.pending_mentions.clear();
                                bar.pending_intent = None;
                                bar.dismiss_mention();
                                bar.refresh_references(cx);
                                bar.refresh_mention(cx);
                            }
                            if matches!(bar.model_available, Some(false)) {
                                bar.model_available = Some(true);
                            }
                        }
                    }
                    Err(error) => {
                        bar.superseded_call_id = None;
                        let run_active = error.code().as_str() == "agent.run_active";
                        if run_active {
                            bar.running = true;
                            bar.stopping = false;
                        }
                        bar.action_error = Some(SharedString::from(
                            crate::i18n::localize_error(&error).message,
                        ));
                        bar.action_retry = (!run_active).then_some(ActionRetry::Send);
                        bar.emit_diff(cx, false);
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "prompt help bar released before send");
            }
        })
        .detach();
    }

    fn set_pending_intent(
        &mut self,
        intent: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_intent = Some(intent);
        self.focus(window, cx);
        cx.notify();
    }

    fn render_turns(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap);
        if self.turns.is_empty() {
            column = column.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(if self.opening {
                        t!("prompt_help.loading").into_owned()
                    } else {
                        t!("prompt_help.empty_hint").into_owned()
                    }),
            );
        }
        for (index, turn) in self.turns.iter().enumerate() {
            if turn.user {
                column = column.child(
                    h_flex().w_full().min_w_0().justify_end().child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .padding(theme.style.space.control_gap)
                            .max_w(theme.style.layout.popover_width)
                            .min_w_0()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap_1()
                                    .when(!turn.mention_labels.is_empty(), |card| {
                                        card.child(h_flex().flex_wrap().gap_1().children(
                                            turn.mention_labels.iter().map(|label| {
                                                Tag::new()
                                                    .outline()
                                                    .with_size(Size::XSmall)
                                                    .child(SharedString::from(label.clone()))
                                                    .into_any_element()
                                            }),
                                        ))
                                    })
                                    .when(!turn.text.trim().is_empty(), |card| {
                                        card.child(
                                            typography(
                                                div().min_w_0().whitespace_normal(),
                                                TypographyRole::Body,
                                                size,
                                                cx,
                                            )
                                            .child(SharedString::from(turn.text.clone())),
                                        )
                                    }),
                            ),
                    ),
                );
            } else {
                let source: Arc<str> = Arc::from(turn.text.as_str());
                let mut assistant = v_flex().w_full().min_w_0().gap_1();
                if !turn.text.is_empty() {
                    assistant = assistant.child(render_markdown_block(
                        ElementId::Name(format!("prompt-help-turn-{index}").into()),
                        &source,
                        false,
                        cx,
                    ));
                }
                if turn.streaming {
                    let entry_id = SharedString::from(format!("prompt-help-{index}"));
                    assistant = assistant.child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(render_thinking_pulse(&entry_id, cx, window))
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("prompt_help.writing").into_owned()),
                            ),
                    );
                }
                column = column.child(assistant);
            }
        }
        if self.stopped && !self.running {
            column = column.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("prompt_help.status.stopped").into_owned()),
            );
        }
        if let Some(error) = self.run_error.as_ref() {
            let localized = localize_error(error);
            let retry = error.retryable() && self.last_turn.is_some();
            column = column.child(
                InlineAlert::new("prompt-help-run-error", localized.message)
                    .tone(StatusTone::Danger)
                    .when_some(localized.external_quote, |alert, quote| alert.detail(quote))
                    .when(retry, |alert| {
                        alert.action(
                            action_button_sized("prompt-help-retry", true, Size::Small, cx)
                                .label(t!("prompt_help.retry").into_owned())
                                .on_click(cx.listener(|bar, _, window, cx| {
                                    bar.retry_last_turn(window, cx);
                                })),
                        )
                    }),
            );
        }
        if let Some(error) = self.action_error.clone() {
            let retry = self.action_retry.is_some();
            column = column.child(
                InlineAlert::new("prompt-help-action-error", error)
                    .tone(StatusTone::Danger)
                    .when(retry, |alert| {
                        alert.action(
                            action_button_sized("prompt-help-action-retry", true, Size::Small, cx)
                                .label(t!("prompt_help.retry").into_owned())
                                .on_click(cx.listener(|bar, _, window, cx| {
                                    bar.retry_action(window, cx);
                                })),
                        )
                    })
                    .when(!retry && self.active_proposal().is_some(), |alert| {
                        alert.action(
                            action_button_sized("prompt-help-error-refine", true, Size::Small, cx)
                                .label(t!("prompt_help.refine").into_owned())
                                .on_click(cx.listener(|bar, _, window, cx| {
                                    bar.action_error = None;
                                    bar.refine(window, cx);
                                })),
                        )
                    }),
            );
        }
        div()
            .id("prompt-help-turns")
            .w_full()
            .min_w_0()
            .max_h(theme.style.size_metrics(Size::Medium).input_height * 6.)
            .overflow_y_scroll()
            .track_scroll(&self.turn_scroll)
            .child(column)
            .into_any_element()
    }

    fn render_input(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let colors = &theme.colors;
        let size = theme.style.default_size;
        let focused = self
            .input
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
        let empty = self
            .input
            .as_ref()
            .is_none_or(|input| input.read(cx).is_empty_including_composition());
        let metrics = theme.style.size_metrics(Size::Small);
        let text_metrics = theme.style.typography(TypographyRole::Control, size);
        let line_height = text_metrics.line_height * text_scale(cx);
        let minimum_height = metrics.input_height;
        let vertical_padding =
            ((minimum_height - line_height) / 2. - theme.style.border.width).max(Pixels::ZERO);
        let frame_chrome = vertical_padding * 2. + theme.style.border.width * 2.;
        let max_height = line_height * 4. + frame_chrome;
        let height = self.input_height.map(|measured| measured.min(max_height));
        let viewport_height = height.map(|height| (height - frame_chrome).max(Pixels::ZERO));
        let composer_border = if focused {
            colors.border.focus
        } else {
            colors.border.default
        };
        let bar = cx.weak_entity();
        let input_bounds = self.input_bounds.clone();
        let input_bounds_owner = cx.weak_entity();
        let scroll = self.input_scroll.clone();
        let overflowing = self
            .input_height
            .is_some_and(|measured| measured > max_height);
        let scrollbar_gutter = Scrollbar::width();
        v_flex()
            .relative()
            .w_full()
            .min_h(minimum_height)
            .when_some(height, |frame, height| frame.h(height))
            .overflow_hidden()
            .px(metrics.input_padding_x)
            .py(vertical_padding)
            .rounded(theme.style.radius.md)
            .bg(colors.surface.sunken)
            .border(theme.style.border.width)
            .border_color(composer_border)
            .when(focused, |frame| {
                frame.shadow(theme.focus_ring(FocusRingPlacement::Inset, colors.surface.sunken))
            })
            .when_some(self.input.clone(), |frame, input| {
                frame.child(
                    div()
                        .relative()
                        .w_full()
                        .min_h_0()
                        .child(
                            div()
                                .id("prompt-help-input-scroll")
                                .w_full()
                                .when_some(viewport_height, |container, height| container.h(height))
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .child(
                                    div()
                                        .w_full()
                                        .flex_shrink_0()
                                        .pr(scrollbar_gutter)
                                        .text_size(text_metrics.size * text_scale(cx))
                                        .line_height(line_height)
                                        .on_children_prepainted(move |children, window, cx| {
                                            let Some(content_height) =
                                                children.first().map(|child| child.size.height)
                                            else {
                                                return;
                                            };
                                            let height = content_height + frame_chrome;
                                            if content_height <= Pixels::ZERO {
                                                return;
                                            }
                                            let bar = bar.clone();
                                            window.defer(cx, move |_, cx| {
                                                if let Some(bar) = bar.upgrade() {
                                                    bar.update(cx, |bar, cx| {
                                                        if bar.input_height != Some(height) {
                                                            bar.input_height = Some(height);
                                                            cx.notify();
                                                        }
                                                    });
                                                }
                                            });
                                        })
                                        .child(input),
                                ),
                        )
                        .when(overflowing, |container| {
                            container.child(
                                Scrollbar::vertical(&scroll)
                                    .id("prompt-help-input-scrollbar")
                                    .mode(ScrollbarMode::Always),
                            )
                        }),
                )
            })
            .when(empty, |frame| {
                frame.child(
                    h_flex()
                        .id("prompt-help-placeholder")
                        .test_support()
                        .absolute()
                        .top(vertical_padding)
                        .left(metrics.input_padding_x)
                        .right(metrics.input_padding_x + scrollbar_gutter)
                        .h(line_height)
                        .items_center()
                        .overflow_hidden()
                        .on_click(cx.listener(|bar, _, window, cx| bar.focus(window, cx)))
                        .child(
                            typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Control,
                                size,
                                cx,
                            )
                            .text_color(colors.text.muted)
                            .child(t!("prompt_help.placeholder").into_owned()),
                        ),
                )
            })
            .on_prepaint(move |bounds, window, cx| {
                if input_bounds.replace(Some(bounds)) == Some(bounds) {
                    return;
                }
                window.defer(cx, move |_, cx| {
                    if let Some(bar) = input_bounds_owner.upgrade()
                        && bar.read(cx).mention.is_active()
                    {
                        cx.notify(bar.entity_id());
                    }
                });
            })
            .id("prompt-help-input-frame")
            .test_support()
            .into_any_element()
    }

    fn render_action(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.running || self.stopping {
            let stopping = self.stopping;
            return action_button_sized("prompt-help-stop", !stopping, Size::Small, cx)
                .label(if stopping {
                    t!("prompt_help.stopping").into_owned()
                } else {
                    t!("prompt_help.stop").into_owned()
                })
                .on_click(cx.listener(|bar, _, _, cx| bar.stop(cx)))
                .into_any_element();
        }
        let has_text = has_real_input(&self.input_text(cx), &self.pending_mentions);
        let node_block = self.node_block_reason(cx);
        let session_ready = self.session.is_some();
        let enabled = !self.sending
            && !self.opening
            && has_text
            && session_ready
            && self.model_available != Some(false)
            && node_block.is_none();
        let label = if self.sending {
            SharedString::from(t!("prompt_help.sending").into_owned())
        } else {
            SharedString::from(t!("prompt_help.send").into_owned())
        };
        let button = MultiStateButton::new("prompt-help-send", ActionState::Idle)
            .with_size(Size::Small)
            .label(ActionState::Idle, label)
            .disabled(!enabled)
            .on_click(cx.listener(|bar, _, window, cx| bar.submit_turn(None, window, cx)));
        let button = if has_text {
            button.variant(gpui_kit::component::button::ButtonVariant::Primary)
        } else {
            button.variant(gpui_kit::component::button::ButtonVariant::Default)
        };
        let reason = if let Some(reason) = node_block {
            Some(reason)
        } else if self.model_available == Some(false) {
            Some(SharedString::from(
                t!("prompt_help.error.no_model_action").into_owned(),
            ))
        } else if !session_ready && !self.opening {
            Some(SharedString::from(
                t!("prompt_help.error.session_unavailable").into_owned(),
            ))
        } else {
            None
        };
        div()
            .id("prompt-help-send-slot")
            .flex_shrink_0()
            .when_some(reason, |slot, reason| {
                slot.tooltip(move |window, cx| Tooltip::new(reason.clone()).build(window, cx))
            })
            .child(button)
            .into_any_element()
    }
}

impl Render for PromptHelpBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let picker = self
            .mention
            .is_active()
            .then(|| {
                let bar = cx.weak_entity();
                let drill_bar = cx.weak_entity();
                let back_bar = cx.weak_entity();
                MentionPicker::new("prompt-help-mention", &self.mention)
                    .on_pick(move |index, window, cx| {
                        if let Some(bar) = bar.upgrade() {
                            bar.update(cx, |bar, cx| {
                                bar.accept_selected_mention(Some(index), window, cx);
                            });
                        }
                    })
                    .on_drill(move |index, window, cx| {
                        if let Some(bar) = drill_bar.upgrade() {
                            bar.update(cx, |bar, cx| {
                                bar.drill_mention(Some(index), window, cx);
                            });
                        }
                    })
                    .on_back(move |window, cx| {
                        if let Some(bar) = back_bar.upgrade() {
                            bar.update(cx, |bar, cx| bar.step_back_mention(window, cx));
                        }
                    })
            })
            .and_then(|picker| {
                let input = self.input.as_ref()?;
                let anchor = ReferenceAnchor::tracking_with_fallback(
                    input.read(cx).tracked_caret_bounds(),
                    self.input_bounds.get(),
                );
                Some(
                    deferred(
                        AttachedOverlay::new(
                            anchor,
                            None,
                            theme.style.space.panel_padding,
                            theme.style.space.control_gap,
                        )
                        .child(
                            div()
                                .id("prompt-help-mention-overlay")
                                .test_support()
                                .w(theme.style.layout.popover_width)
                                .max_w(theme.style.layout.popover_width)
                                .min_w_0()
                                .occlude()
                                .child(picker),
                        ),
                    )
                    .into_any_element(),
                )
            });
        let pending_mentions = render_pending_mention_tray(
            "prompt-help",
            &self.pending_mentions,
            cx,
            |bar, key, cx| bar.remove_pending_mention(key, cx),
            None,
        );
        let turns = self.render_turns(window, cx);
        let input = self.render_input(window, cx);
        let action = self.render_action(cx);
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                Icon::new(concept(Concept::Assistant))
                    .with_size(Size::Small)
                    .text_color(theme.colors.text.secondary),
            )
            .child(
                typography(div().flex_shrink_0(), TypographyRole::Control, size, cx)
                    .child(t!("prompt_help.title").into_owned()),
            )
            .child(
                typography(
                    div().flex_1().min_w_0().truncate(),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(self.node_name.clone())),
            )
            .child(
                action_button_sized(
                    "prompt-help-open-assistant",
                    self.session_file.is_some(),
                    Size::Small,
                    cx,
                )
                .ghost()
                .label(t!("prompt_help.open_in_assistant").into_owned())
                .on_click(cx.listener(|bar, _, _, cx| bar.open_in_assistant(cx))),
            )
            .child(
                IconButton::new(
                    "prompt-help-close",
                    Icon::new(concept(Concept::Close)),
                    t!("prompt_help.close").into_owned(),
                )
                .with_size(Size::Small)
                .on_click(cx.listener(|bar, _, _, cx| bar.close(cx))),
            );
        let node_block_reason = self.node_block_reason(cx);
        let node_alert = node_block_reason.clone().map(|reason| {
            InlineAlert::new("prompt-help-node-blocked", reason).tone(StatusTone::Warning)
        });
        let model_alert = (self.model_available == Some(false)).then(|| {
            InlineAlert::new(
                "prompt-help-no-model",
                t!("prompt_help.error.no_model_title").into_owned(),
            )
            .tone(StatusTone::Warning)
            .detail(t!("prompt_help.error.no_model_body").into_owned())
            .action(
                action_button_sized(
                    "prompt-help-no-model-open-assistant",
                    self.session_file.is_some(),
                    Size::Small,
                    cx,
                )
                .label(t!("prompt_help.open_in_assistant").into_owned())
                .on_click(cx.listener(|bar, _, _, cx| bar.open_in_assistant(cx))),
            )
        });
        let has_neighbor_shots = self.has_neighbor_shots(cx);
        let chips = [
            "write_fully",
            "match_neighbors",
            "add_detail",
            "more_cinematic",
            "shorter",
            "change_scene",
        ]
        .into_iter()
        .filter(|key| *key != "match_neighbors" || has_neighbor_shots)
        .map(|key| {
            let selected = self.pending_intent == Some(key);
            let disabled = self.running
                || self.stopping
                || self.sending
                || self.opening
                || self.session.is_none()
                || self.model_available == Some(false)
                || node_block_reason.is_some();
            let button = action_button_sized(
                SharedString::from(format!("prompt-help-chip-{key}")),
                !disabled,
                Size::Small,
                cx,
            )
            .label(intent_label(key));
            let button = if selected { button.secondary() } else { button };
            button
                .when(key == "match_neighbors", |button| {
                    button.tooltip(t!("prompt_help.chip.match_neighbors_hint").into_owned())
                })
                .on_click(cx.listener(move |bar, _, window, cx| {
                    if key == "change_scene" {
                        bar.set_pending_intent("change_scene", window, cx);
                    } else {
                        bar.submit_turn(Some(key), window, cx);
                    }
                }))
                .into_any_element()
        });
        let quick_chips = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_1()
            .children(chips);
        let caption = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("prompt_help.caption").into_owned()),
            );
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(header)
            .child(turns)
            .children(node_alert)
            .children(model_alert)
            .when_some(pending_mentions, |column, tray| column.child(tray))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_end()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(input))
                    .child(action),
            )
            .when_some(picker, |column, picker| column.child(picker))
            .child(quick_chips)
            .child(caption);
        v_flex()
            .id("prompt-help-bar")
            .test_support()
            .w_full()
            .min_w_0()
            .capture_key_down(cx.listener(|bar, event: &KeyDownEvent, window, cx| {
                if bar.handle_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(theme.style.space.control_gap)
                    .w_full()
                    .min_w_0()
                    .child(body),
            )
    }
}

pub(crate) fn render_prompt_proposal_actions(
    bar: &Entity<PromptHelpBar>,
    cx: &App,
) -> Option<AnyElement> {
    let status = bar.read(cx).effective_proposal_status()?;
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    let weak = bar.downgrade();
    let shortcut_weak = weak.clone();
    let stale = bar.read(cx).proposal_stale();
    let diff_visible = bar.read(cx).diff_visible();
    let accept_enabled = bar.read(cx).accept_enabled(cx);
    let accept_reason = bar.read(cx).accept_disabled_reason(cx);
    let accept_busy = bar.read(cx).accept_busy;
    let discard_busy = bar.read(cx).discard_busy;
    let summary = bar.read(cx).proposal_summary_text();
    let diagnostics = bar.read(cx).proposal_diagnostics_lines();
    let mut row = v_flex()
        .id("prompt-help-proposal-actions")
        .test_support()
        .w_full()
        .min_w_0()
        .gap_1()
        .capture_key_down(move |event: &KeyDownEvent, window, cx: &mut App| {
            if event.keystroke.key == "escape" {
                if let Some(bar) = shortcut_weak.upgrade() {
                    bar.update(cx, |bar, cx| bar.close(cx));
                }
                cx.stop_propagation();
                return;
            }
            let secondary = if cfg!(target_os = "macos") {
                event.keystroke.modifiers.platform
            } else {
                event.keystroke.modifiers.control
            };
            if secondary && event.keystroke.key == "enter" && !event.keystroke.modifiers.shift {
                if let Some(bar) = shortcut_weak.upgrade() {
                    bar.update(cx, |bar, cx| bar.accept(window, cx));
                }
                cx.stop_propagation();
            }
        });
    match status {
        app::PromptProposalStatus::Pending => {
            row = row.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("prompt_help.status.proposing").into_owned()),
            );
            return Some(row.into_any_element());
        }
        app::PromptProposalStatus::Invalid => {
            let first = diagnostics.first().cloned().unwrap_or_else(|| {
                SharedString::from(t!("prompt_help.status.invalid").into_owned())
            });
            let detail = if diagnostics.len() > 1 {
                Some(SharedString::from(
                    diagnostics[1..]
                        .iter()
                        .map(|line| line.to_string())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ))
            } else {
                None
            };
            let refine_weak = weak.clone();
            row = row.child(
                InlineAlert::new("prompt-help-diagnostics", first)
                    .tone(StatusTone::Danger)
                    .when_some(detail, |alert, detail| alert.detail(detail))
                    .action(
                        action_button_sized(
                            "prompt-help-diagnostics-refine",
                            true,
                            Size::Small,
                            cx,
                        )
                        .label(t!("prompt_help.refine").into_owned())
                        .on_click(move |_, window, cx| {
                            if let Some(bar) = refine_weak.upgrade() {
                                bar.update(cx, |bar, cx| bar.refine(window, cx));
                            }
                        }),
                    ),
            );
        }
        app::PromptProposalStatus::Valid => {
            if stale {
                row = row.child(
                    InlineAlert::new("prompt-help-stale", t!("prompt_help.stale").into_owned())
                        .tone(StatusTone::Warning),
                );
            }
            if let Some(summary) = summary {
                row = row.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(SharedString::from(summary)),
                );
            }
        }
        app::PromptProposalStatus::Accepted
        | app::PromptProposalStatus::Discarded
        | app::PromptProposalStatus::Superseded => return None,
    }
    if matches!(
        status,
        app::PromptProposalStatus::Valid | app::PromptProposalStatus::Invalid
    ) {
        let toggle_weak = weak.clone();
        let discard_weak = weak.clone();
        let refine_weak = weak.clone();
        let accept_weak = weak.clone();
        let toggle = action_button_sized(
            "prompt-help-toggle-diff",
            matches!(status, app::PromptProposalStatus::Valid),
            Size::Small,
            cx,
        )
        .ghost()
        .label(if diff_visible {
            t!("prompt_help.edit_prompt").into_owned()
        } else {
            t!("prompt_help.view_changes").into_owned()
        })
        .on_click(move |_, _, cx| {
            if let Some(bar) = toggle_weak.upgrade() {
                bar.update(cx, |bar, cx| bar.toggle_diff(cx));
            }
        });
        let discard = action_button_sized(
            "prompt-help-discard",
            !discard_busy && !accept_busy,
            Size::Small,
            cx,
        )
        .ghost()
        .label(t!("prompt_help.discard").into_owned())
        .on_click(move |_, _, cx| {
            if let Some(bar) = discard_weak.upgrade() {
                bar.update(cx, |bar, cx| bar.discard(cx));
            }
        });
        let refine = action_button_sized("prompt-help-refine", true, Size::Small, cx)
            .ghost()
            .label(t!("prompt_help.refine").into_owned())
            .on_click(move |_, window, cx| {
                if let Some(bar) = refine_weak.upgrade() {
                    bar.update(cx, |bar, cx| bar.refine(window, cx));
                }
            });
        let mut actions = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_1()
            .child(toggle)
            .child(discard)
            .child(refine);
        if matches!(status, app::PromptProposalStatus::Valid) {
            let mut accept =
                action_button_sized("prompt-help-accept", accept_enabled, Size::Small, cx)
                    .primary()
                    .label(t!("prompt_help.accept").into_owned())
                    .on_click(move |_, window, cx| {
                        if let Some(bar) = accept_weak.upgrade() {
                            bar.update(cx, |bar, cx| bar.accept(window, cx));
                        }
                    });
            if let Some(reason) = accept_reason.clone() {
                accept = accept.tooltip(reason);
            }
            actions = actions.child(accept);
        }
        row = row.child(actions);
    }
    Some(row.into_any_element())
}

#[derive(Clone)]
pub(crate) struct PromptProposalCardActions {
    pub(crate) on_toggle: Rc<dyn Fn(&mut Window, &mut App)>,
    pub(crate) on_apply: Rc<dyn Fn(&mut Window, &mut App)>,
    pub(crate) on_discard: Rc<dyn Fn(&mut Window, &mut App)>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "the card renders proposal state, target state and actions explicitly"
)]
pub(crate) fn render_prompt_proposal_card(
    call_id: &str,
    proposal: &app::PromptProposal,
    expanded: bool,
    target_name: Option<String>,
    live_prompt: Option<&str>,
    locked: bool,
    missing: bool,
    running: bool,
    busy: bool,
    actions: PromptProposalCardActions,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let status = proposal.status();
    let valid = matches!(status, app::PromptProposalStatus::Valid);
    let stale = valid && live_prompt.is_some_and(|live| proposal_stale(live, proposal));
    let summary = proposal_summary(proposal);
    let diagnostics = proposal_diagnostics(proposal.diagnostics());
    let diff_before = if stale {
        live_prompt.unwrap_or(proposal.base_prompt())
    } else {
        proposal.base_prompt()
    };
    let display = build_proposal_diff(diff_before, proposal.proposed_prompt());
    let can_decide = valid || matches!(status, app::PromptProposalStatus::Invalid);
    let apply_enabled = valid && !stale && !locked && !missing && !running && !busy;
    let apply_reason = if missing {
        Some(SharedString::from(
            t!("prompt_help.disabled.missing").into_owned(),
        ))
    } else if locked {
        Some(SharedString::from(
            t!("prompt_help.disabled.locked").into_owned(),
        ))
    } else if stale {
        Some(SharedString::from(
            t!("prompt_help.disabled.stale").into_owned(),
        ))
    } else if running {
        Some(SharedString::from(
            t!("prompt_help.disabled.running").into_owned(),
        ))
    } else if matches!(status, app::PromptProposalStatus::Pending) {
        Some(SharedString::from(
            t!("prompt_help.disabled.pending").into_owned(),
        ))
    } else if matches!(status, app::PromptProposalStatus::Invalid) {
        Some(SharedString::from(
            t!("prompt_help.disabled.invalid").into_owned(),
        ))
    } else {
        None
    };
    let mut column = Surface::new()
        .variant(SurfaceVariant::Card)
        .padding(theme.style.space.control_gap)
        .w_full()
        .min_w_0()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    Icon::new(concept(Concept::Assistant))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.secondary),
                )
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Control,
                        size,
                        cx,
                    )
                    .child(
                        target_name
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| SharedString::from(call_id.to_owned())),
                    ),
                )
                .child(
                    Tag::new()
                        .outline()
                        .with_size(Size::XSmall)
                        .child(proposal_status_label(status)),
                ),
        );
    if let Some(summary) = summary {
        column = column.child(div().min_w_0().child(styled_plain_text(
            ElementId::Name(format!("prompt-proposal-summary-{call_id}").into()),
            SharedString::from(summary),
            TypographyRole::Body,
            theme.colors.text.secondary,
            selection,
            cx,
        )));
    }
    if matches!(status, app::PromptProposalStatus::Invalid) {
        for (index, message) in diagnostics.iter().enumerate() {
            column = column.child(selectable_alert(
                ElementId::Name(format!("prompt-proposal-diagnostic-{call_id}-{index}").into()),
                message.clone(),
                None,
                StatusTone::Danger,
                None,
                None,
                selection,
                cx,
            ));
        }
    }
    if stale {
        column = column.child(selectable_alert(
            ElementId::Name(format!("prompt-proposal-stale-{call_id}").into()),
            SharedString::from(t!("prompt_help.stale").into_owned()),
            None,
            StatusTone::Warning,
            None,
            None,
            selection,
            cx,
        ));
    }
    let decided = matches!(
        status,
        app::PromptProposalStatus::Accepted
            | app::PromptProposalStatus::Discarded
            | app::PromptProposalStatus::Superseded
    );
    if valid || decided {
        column = column.child(render_compact_diff(
            &display,
            if expanded { 12 } else { 6 },
            call_id,
            selection,
            cx,
        ));
    }
    if valid || can_decide || decided {
        column = column.child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_1()
                .when(valid || decided, |row| {
                    row.child(
                        action_button_sized(
                            SharedString::from(format!("prompt-proposal-toggle-{call_id}")),
                            true,
                            Size::Small,
                            cx,
                        )
                        .ghost()
                        .label(if expanded {
                            t!("prompt_help.hide_changes").into_owned()
                        } else {
                            t!("prompt_help.show_changes").into_owned()
                        })
                        .on_click({
                            let on_toggle = actions.on_toggle.clone();
                            move |_, window, cx| (on_toggle)(window, cx)
                        }),
                    )
                })
                .when(can_decide, |row| {
                    let on_discard = actions.on_discard.clone();
                    row.child(
                        action_button_sized(
                            SharedString::from(format!("prompt-proposal-discard-{call_id}")),
                            !busy,
                            Size::Small,
                            cx,
                        )
                        .ghost()
                        .label(t!("prompt_help.discard").into_owned())
                        .on_click(move |_, window, cx| (on_discard)(window, cx)),
                    )
                })
                .when(valid, |row| {
                    let on_apply = actions.on_apply.clone();
                    let mut apply = action_button_sized(
                        SharedString::from(format!("prompt-proposal-apply-{call_id}")),
                        apply_enabled,
                        Size::Small,
                        cx,
                    )
                    .primary()
                    .label(t!("prompt_help.apply").into_owned())
                    .on_click(move |_, window, cx| (on_apply)(window, cx));
                    if let Some(reason) = apply_reason.clone() {
                        apply = apply.tooltip(reason);
                    }
                    row.child(apply)
                }),
        );
    }
    column.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::mention_picker::MentionCandidate;
    use gpui_kit::AppContext as _;
    use gpui_kit::test::TestWindowExt as _;

    #[test]
    fn word_diff_reports_inserts_deletes_and_replacements() {
        let segments = word_diff("a quick brown fox", "a slow brown fox");
        assert!(
            segments
                .iter()
                .any(|segment| segment.kind == DiffKind::Delete && segment.text == "quick")
        );
        assert!(
            segments
                .iter()
                .any(|segment| segment.kind == DiffKind::Insert && segment.text == "slow")
        );
        assert!(
            segments
                .iter()
                .any(|segment| segment.kind == DiffKind::Equal && segment.text.contains("brown"))
        );
        let inserted = word_diff("red", "red and blue");
        assert!(
            inserted
                .iter()
                .any(|segment| segment.kind == DiffKind::Insert && segment.text.contains("and"))
        );
        let deleted = word_diff("red and blue", "red");
        assert!(
            deleted
                .iter()
                .any(|segment| segment.kind == DiffKind::Delete && segment.text.contains("blue"))
        );
    }

    #[test]
    fn word_diff_handles_unicode_whitespace_and_unchanged_text() {
        assert_eq!(
            word_diff("same text", "same text"),
            vec![DiffSegment {
                kind: DiffKind::Equal,
                text: "same text".to_owned()
            }]
        );
        let segments = word_diff("雨夜 @{linxiao#desc}\n", "雨夜 @{linxiao#desc} 回头\n");
        let display = build_proposal_diff("雨夜 @{linxiao#desc}", "雨夜 @{linxiao#desc} 回头");
        assert_eq!(display.source, "雨夜 @{linxiao#desc} 回头");
        assert!(
            display
                .highlights
                .iter()
                .any(|highlight| highlight.tone == SourceHighlightTone::Added)
        );
        assert!(
            segments
                .iter()
                .any(|segment| segment.kind == DiffKind::Equal)
        );
    }

    #[test]
    fn proposal_diff_keeps_references_in_removed_and_added_segments() {
        let display = build_proposal_diff(
            "alpha @{linxiao#desc} beta",
            "alpha @{linxiao/default#desc} gamma",
        );
        assert!(display.source.contains("alpha"));
        assert!(display.source.contains("@{linxiao#desc}"));
        assert!(display.source.contains("@{linxiao/default#desc}"));
        assert!(display.source.contains("gamma"));
        assert!(
            display
                .highlights
                .iter()
                .any(|highlight| highlight.tone == SourceHighlightTone::Removed)
        );
        assert!(
            display
                .highlights
                .iter()
                .any(|highlight| highlight.tone == SourceHighlightTone::Added)
        );
        for highlight in &display.highlights {
            assert!(display.source.is_char_boundary(highlight.range.start));
            assert!(display.source.is_char_boundary(highlight.range.end));
        }
    }

    #[test]
    fn template_candidates_become_pending_template_mentions() {
        let candidate = MentionCandidate::template_fixture(
            "prompt/cinematic",
            app::TemplateKind::Fragment,
            app::TemplateScope::Project,
        );
        let pending = crate::agent::composer::pending_mention_from_candidate(&candidate)
            .expect("template pending mention");
        assert_eq!(pending.key, "template:prompt/cinematic");
        assert_eq!(pending.template_kind, Some(app::TemplateKind::Fragment));
        assert!(matches!(
            pending.reference,
            Some(app::MentionCandidateRef::Template {
                kind: app::TemplateKind::Fragment,
                scope: app::TemplateScope::Project,
                ..
            })
        ));
    }

    #[test]
    fn proposal_staleness_compares_live_prompt_to_base() {
        assert!(!prompts_stale("base", "base"));
        assert!(prompts_stale("edited", "base"));
    }

    #[test]
    fn proposal_status_labels_cover_all_states() {
        for status in [
            app::PromptProposalStatus::Pending,
            app::PromptProposalStatus::Valid,
            app::PromptProposalStatus::Invalid,
            app::PromptProposalStatus::Accepted,
            app::PromptProposalStatus::Discarded,
            app::PromptProposalStatus::Superseded,
        ] {
            assert!(!proposal_status_label(status).is_empty());
        }
        assert!(proposal_actionable(app::PromptProposalStatus::Valid));
        assert!(proposal_actionable(app::PromptProposalStatus::Invalid));
        assert!(proposal_actionable(app::PromptProposalStatus::Pending));
        assert!(!proposal_actionable(app::PromptProposalStatus::Accepted));
        assert!(!proposal_actionable(app::PromptProposalStatus::Discarded));
        assert!(!proposal_actionable(app::PromptProposalStatus::Superseded));
    }

    const HELP_ENTITY: &str = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Base">
    <desc>Base description</desc>
  </variant>
</entity>
"#;

    struct PromptHelpProject {
        runtime: tokio::runtime::Runtime,
        harness: app::test_support::TestAppHarness,
        state: gpui_kit::Entity<AppState>,
        _directory: tempfile::TempDir,
    }

    fn start_prompt_help_project(cx: &mut gpui_kit::TestAppContext) -> PromptHelpProject {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Prompt help")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = app::WorkspacePath::parse("entities/hero.xml").expect("entity path");
        runtime
            .block_on(handle.write_project_file(&path, HELP_ENTITY, None))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        PromptHelpProject {
            runtime,
            harness,
            state,
            _directory: directory,
        }
    }

    #[gpui_kit::test]
    fn mention_picker_mounts_in_an_attached_overlay_and_picks_a_reference(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_prompt_help_project(cx);
        let node = SymbolId::parse("hero").expect("node symbol");
        let (bar, window) = cx.add_window_view(|window, cx| {
            PromptHelpBar::new(
                project.state.clone(),
                None,
                node,
                app::SymbolScope::Global,
                "Hero".to_owned(),
                "paint a doorway".to_owned(),
                None,
                window,
                cx,
            )
        });
        let input = window.update(|_, cx| bar.read(cx).input.clone().expect("prompt help editor"));
        window.update(|window, cx| {
            input.update(cx, |editor, cx| {
                editor.focus(window, cx);
                let len = editor.source_text().len();
                editor
                    .replace_caret_source_range(0..len, "@", window, cx)
                    .expect("mention trigger");
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(bar.read(cx).mention.is_active());
            assert!(window.try_find("prompt-help-mention-overlay").is_some());
        });
        let address = window.update(|_, cx| {
            bar.read(cx)
                .mention
                .selected()
                .expect("selected candidate")
                .address()
                .to_owned()
        });
        let row = ElementId::Name(SharedString::from(format!("prompt-help-mention-{address}")));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click(row, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!bar.read(cx).mention.is_active());
            assert_eq!(input.read(cx).source_text(), format!("@{{{address}}}"));
            assert!(window.try_find("prompt-help-mention-overlay").is_none());
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }
}
