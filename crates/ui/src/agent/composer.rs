use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{Scrollbar, ScrollbarMode, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Side, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, *};
use project_model::{SearchForms, SearchMatcher, SearchQuery};
use rich_text::{EditorEvent, RichTextEditor, escape_backslashes, unescape_markdown};
use rust_i18n::t;

use theme::{AppTheme, TypographyRole};

use crate::builtin_names::builtin_template_name;
use crate::design::icons::{Concept, concept};
use crate::design::dialog::AppDialogWindowExt as _;
use crate::design::toast::Toast;
use crate::design::{
    ActionState, AppDialog, AppMenu, AppMenuItem, ComposerFrame, DialogActions, DialogSize,
    DialogVariant, Field, IconButton, IconButtonVariant, InlineAlert, InputField, MENTION_LIMIT,
    MentionAcceptance, MentionCandidate, MentionCandidateKind, MentionPicker, MentionState,
    MultiStateButton, SelectTrigger, SelectTriggerVariant, StatusBadge, StatusBadgeVariant,
    StatusTone, Surface, SurfaceVariant, action_button, action_button_sized,
    apply_mention,
    check_menu_item, completion_with_recency_in_scope, contain_vertical_scroll, insert_reference,
    mention_page_size, mention_refinement_marker, recent_mentions, record_recent_mention,
    reference_addresses, reference_catalog_in_scope,
    reopen_closed_chip_for_refinement_in_scope, text_scale, typography,
    with_description_only,
};
use crate::format;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::plugin_ui;
use crate::state::AppState;
use crate::state::preferences::{AGENT_DEFAULT_MODEL_KEY, agent_model_key};
use crate::workspace::semantic_library::SemanticLibraryDrag;

pub const COMPOSER_MIN_ROWS: usize = 1;
pub const COMPOSER_MAX_ROWS: usize = 8;
const CONTEXT_WARNING_PERCENT: f64 = 80.;
const CONTEXT_LIMIT_PRESETS: [u64; 5] = [32_000, 64_000, 128_000, 200_000, 500_000];
const COMPOSER_TOOLBAR_SINGLE_ROW_MIN_WIDTH: f32 = 620.;
const COMPOSER_TOOLBAR_LABELS_MIN_WIDTH: f32 = 340.;
const COMPOSER_USAGE_PERCENT_MIN_WIDTH: f32 = 260.;

pub(crate) fn resolve_surface_label(key: &str) -> Option<SharedString> {
    let natural = key.contains(' ')
        || key.chars().any(|character| !character.is_ascii())
        || key
            .chars()
            .next()
            .is_some_and(|character| character.is_uppercase())
        || !key.contains('.');
    natural.then(|| SharedString::from(key.to_owned()))
}

pub(crate) fn surface_loading_row(cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    h_flex()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(Spinner::new())
        .child(
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("agent.plugin.checking").into_owned()),
        )
        .into_any_element()
}

pub(crate) fn surface_empty_caption(cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    typography(
        div().w_full().min_w_0().whitespace_normal(),
        TypographyRole::Caption,
        size,
        cx,
    )
    .text_color(theme.colors.text.muted)
    .child(t!("agent.plugin.surface_empty").into_owned())
    .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComposerToolbarLayout {
    Compact,
    Labeled,
    SingleRow,
}

fn composer_toolbar_layout(width: Option<Pixels>, cx: &App) -> ComposerToolbarLayout {
    let Some(width) = width else {
        return ComposerToolbarLayout::Compact;
    };
    let scale = text_scale(cx);
    if width >= px(COMPOSER_TOOLBAR_SINGLE_ROW_MIN_WIDTH) * scale {
        ComposerToolbarLayout::SingleRow
    } else if width >= px(COMPOSER_TOOLBAR_LABELS_MIN_WIDTH) * scale {
        ComposerToolbarLayout::Labeled
    } else {
        ComposerToolbarLayout::Compact
    }
}

fn composer_usage_percent_visible(width: Option<Pixels>, scale: f32) -> bool {
    width.is_some_and(|width| width >= px(COMPOSER_USAGE_PERCENT_MIN_WIDTH) * scale)
}

fn ghost_select_trigger_width(
    label: Option<&str>,
    theme: &AppTheme,
    window: &Window,
    cx: &App,
) -> Pixels {
    let metrics = theme.style.size_metrics(Size::Small);
    let padding = crate::design::scaled(metrics.button_padding_x, cx);
    let gap = crate::design::scaled(metrics.gap, cx);
    let icon = crate::design::scaled(metrics.icon, cx);
    let mut width = padding * 2. + icon * 2. + gap;
    if let Some(label) = label {
        width += gap;
        let text_metrics = theme.style.typography(TypographyRole::Button, Size::Small);
        let text_font = Font {
            weight: text_metrics.weight,
            ..font(text_metrics.family)
        };
        let run = TextRun {
            len: label.len(),
            font: text_font,
            color: theme.colors.text.primary,
            ..TextRun::default()
        };
        width += window
            .text_system()
            .shape_line(
                SharedString::from(label.to_owned()),
                crate::design::scaled(text_metrics.size, cx),
                &[run],
                None,
            )
            .width()
            .ceil();
    }
    width
}

fn labeled_toolbar_shows_reasoning_label(
    model_label: &SharedString,
    reasoning_label: &SharedString,
    theme: &AppTheme,
    toolbar_width: Option<Pixels>,
    window: &Window,
    cx: &App,
) -> bool {
    let Some(toolbar_width) = toolbar_width else {
        return false;
    };
    let model_width = ghost_select_trigger_width(Some(model_label.as_str()), theme, window, cx);
    let reasoning_width =
        ghost_select_trigger_width(Some(reasoning_label.as_str()), theme, window, cx);
    let permission_width = ghost_select_trigger_width(None, theme, window, cx);
    let gaps = theme.style.space.field_detail_gap * 2.;
    model_width + reasoning_width + permission_width + gaps <= toolbar_width
}

fn context_warning(usage: &app::ContextUsage) -> bool {
    usage.tokens >= usage.compact_at || usage.percent >= CONTEXT_WARNING_PERCENT
}

fn context_limit_presets(model_context_window: u64) -> Vec<u64> {
    CONTEXT_LIMIT_PRESETS
        .into_iter()
        .filter(|preset| model_context_window == 0 || *preset < model_context_window)
        .collect()
}

fn model_max_context_available(model_context_window: u64) -> bool {
    model_context_window > app::AUTO_CONTEXT_LIMIT
}

fn auto_context_limit_checked(
    selected: app::ContextLimit,
    model_context_window: u64,
) -> bool {
    match selected {
        app::ContextLimit::Auto => true,
        app::ContextLimit::ModelMax => !model_max_context_available(model_context_window),
        app::ContextLimit::Custom(_) => false,
    }
}

fn custom_context_limit_value(selected: app::ContextLimit) -> Option<u64> {
    match selected {
        app::ContextLimit::Auto | app::ContextLimit::ModelMax => None,
        app::ContextLimit::Custom(value) => Some(value),
    }
}

fn parse_context_limit_input(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (number, multiplier) = if let Some(number) = lower.strip_suffix('k') {
        (number.trim(), 1_000u64)
    } else if let Some(number) = lower.strip_suffix('m') {
        (number.trim(), 1_000_000u64)
    } else {
        (lower.as_str(), 1u64)
    };
    let digits: String = number
        .chars()
        .filter(|character| !matches!(character, ',' | '_'))
        .collect();
    if digits.is_empty() || !digits.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(multiplier)
}

fn context_limit_in_range(limit: u64, model_context_window: u64) -> bool {
    limit >= app::MIN_SESSION_CONTEXT_LIMIT
        && (model_context_window == 0 || limit <= model_context_window)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterAction {
    Send,
    InsertNewline,
    Ignore,
}

pub fn enter_action(shift: bool, composing: bool, empty: bool) -> EnterAction {
    if composing {
        EnterAction::Ignore
    } else if shift {
        EnterAction::InsertNewline
    } else if empty {
        EnterAction::Ignore
    } else {
        EnterAction::Send
    }
}

#[derive(Clone, Debug)]
pub struct ComposerModel {
    label: SharedString,
    selection: app::ModelSelection,
    thinking_levels: Vec<app::ThinkingLevel>,
}

impl ComposerModel {
    pub fn new(
        label: impl Into<SharedString>,
        selection: app::ModelSelection,
        thinking_levels: Vec<app::ThinkingLevel>,
    ) -> Self {
        Self {
            label: label.into(),
            selection,
            thinking_levels,
        }
    }

    fn key(&self) -> String {
        agent_model_key(&self.selection.provider_id, &self.selection.model_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginCommand {
    pub(crate) plugin_name: String,
    pub(crate) short_name: String,
    pub(crate) name: String,
    pub(crate) command: String,
    pub(crate) label: String,
    pub(crate) description: String,
}

impl PluginCommand {
    pub(crate) fn new(
        plugin_name: impl Into<String>,
        short_name: impl Into<String>,
        name: impl Into<String>,
        label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        let short_name = short_name.into();
        let name = name.into();
        let command = format!("/{short_name}:{name}");
        Self {
            plugin_name: plugin_name.into(),
            short_name,
            name,
            command,
            label: label.into(),
            description: description.into(),
        }
    }

    pub(crate) fn from_view(view: app::AssistantCommandView) -> Self {
        Self {
            plugin_name: view.plugin_name().to_owned(),
            short_name: view.short_name().to_owned(),
            name: view.name().to_owned(),
            command: view.command().to_owned(),
            label: view.label().to_owned(),
            description: view.description().to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginCommandInvocation {
    pub(crate) short_name: String,
    pub(crate) name: String,
    pub(crate) args: String,
    pub(crate) range: Range<usize>,
    pub(crate) line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingCommand {
    original_text: String,
    range: Range<usize>,
    line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PluginCommandEffect {
    Clear,
    Replace(String),
    Toast(String),
    Busy,
    Unavailable,
    ArgsTooLong,
    Error(String),
}

pub(crate) fn plugin_command_effect(
    result: Result<app::AssistantCommandResult, app::AssistantCommandError>,
) -> PluginCommandEffect {
    match result {
        Ok(app::AssistantCommandResult::InsertText(text)) => PluginCommandEffect::Replace(text),
        Ok(app::AssistantCommandResult::Toast(text)) => PluginCommandEffect::Toast(text),
        Ok(app::AssistantCommandResult::None) => PluginCommandEffect::Clear,
        Ok(_) => PluginCommandEffect::Clear,
        Err(error) if error.is_busy() => PluginCommandEffect::Busy,
        Err(app::AssistantCommandError::Unavailable) => PluginCommandEffect::Unavailable,
        Err(app::AssistantCommandError::ArgsTooLong) => PluginCommandEffect::ArgsTooLong,
        Err(app::AssistantCommandError::Failed(error)) => {
            PluginCommandEffect::Error(crate::i18n::localize_error(&error).message)
        }
        Err(_) => PluginCommandEffect::Unavailable,
    }
}

pub(crate) fn parse_plugin_command(
    text: &str,
    commands: &[PluginCommand],
) -> Option<PluginCommandInvocation> {
    let line_end = text.find('\n').unwrap_or(text.len());
    let first_line = &text[..line_end];
    if !text[line_end..].trim().is_empty() {
        return None;
    }
    let leading = first_line.len() - first_line.trim_start().len();
    let content = &first_line[leading..];
    if !content.starts_with('/') {
        return None;
    }
    for command in commands {
        let Some(rest) = content.strip_prefix(command.command.as_str()) else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            continue;
        }
        return Some(PluginCommandInvocation {
            short_name: command.short_name.clone(),
            name: command.name.clone(),
            args: unescape_markdown(rest.trim()),
            range: leading..line_end,
            line: content.to_owned(),
        });
    }
    None
}

fn apply_plugin_command_text(
    current: &str,
    pending: &PendingCommand,
    replacement: &str,
) -> Option<String> {
    if current != pending.original_text {
        return None;
    }
    let existing = current.get(pending.range.clone())?;
    if existing != pending.line {
        return None;
    }
    let mut next =
        String::with_capacity(current.len().saturating_sub(existing.len()) + replacement.len());
    next.push_str(&current[..pending.range.start]);
    next.push_str(replacement);
    next.push_str(&current[pending.range.end..]);
    Some(next)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingMention {
    pub key: String,
    pub label: String,
    pub reference: Option<app::MentionCandidateRef>,
    pub template_kind: Option<app::TemplateKind>,
    pub default_source: Option<String>,
    pub restored: Option<app::AgentMention>,
}

impl PendingMention {
    pub fn is_default(&self) -> bool {
        self.default_source.is_some()
    }
}

pub(crate) fn push_pending_mention(pending: &mut Vec<PendingMention>, mention: PendingMention) {
    if !pending.iter().any(|item| item.key == mention.key) {
        pending.push(mention);
    }
}

pub(crate) fn has_real_input(text: &str, mentions: &[PendingMention]) -> bool {
    !text.trim().is_empty() || mentions.iter().any(|mention| !mention.is_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendButtonStyle {
    Outline,
    Primary,
}

fn send_button_style(_running: bool, has_text: bool) -> SendButtonStyle {
    if has_text {
        SendButtonStyle::Primary
    } else {
        SendButtonStyle::Outline
    }
}

pub(crate) fn outgoing_text(text: &str, mentions: &[PendingMention]) -> String {
    let text = unescape_markdown(text);
    let defaults = mentions
        .iter()
        .filter_map(|mention| mention.default_source.as_deref())
        .collect::<Vec<_>>();
    if defaults.is_empty() {
        return text;
    }
    let mut combined = defaults.join(" ");
    if !text.trim().is_empty() {
        combined.push(' ');
        combined.push_str(&text);
    }
    combined
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    Send {
        text: SharedString,
        mentions: Vec<PendingMention>,
        selection: Option<app::ModelSelection>,
        default_thinking_level: Option<app::ThinkingLevel>,
    },
    ModelChanged {
        selection: Option<(String, String)>,
    },
    ThinkingLevelChanged {
        model_key: String,
        level: Option<app::ThinkingLevel>,
    },
    ApprovalPolicyChanged(app::AgentApprovalPolicy),
    ContextLimitChanged(app::ContextLimit),
    Compact,
    Stop,
    RunPluginCommand {
        short_name: String,
        name: String,
        args: String,
    },
    CancelPluginProcessing,
    PreviewTemplate {
        id: String,
    },
    QueryMentions {
        request_id: u64,
        scope: app::MentionScope,
        text: String,
    },
    ReferenceActivated(String),
    ReferenceJumpRequested(String),
}

impl EventEmitter<ComposerEvent> for Composer {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtTriggerKind {
    Unified,
    Templates,
    Canvas,
    Assets,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AtTrigger {
    pub(crate) kind: AtTriggerKind,
    pub(crate) query: String,
    pub(crate) range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlashTrigger {
    pub(crate) query: String,
    pub(crate) range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MentionContext {
    Trigger(AtTrigger),
    Slash(SlashTrigger),
    Completion(Range<usize>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RemoteMentionRequest {
    trigger: AtTrigger,
    scope: app::MentionScope,
}

fn is_trigger_boundary(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '(' | '[' | '{' | ',' | ';' | ':' | '，' | '。' | '（' | '【' | '、' | '：'
        )
}

pub(crate) fn parse_at_trigger(text: &str, cursor: usize) -> Option<AtTrigger> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let before = &text[..cursor];
    let at_index = before.rfind('@')?;
    if at_index > 0 {
        let prev = before[..at_index].chars().next_back()?;
        if !is_trigger_boundary(prev) {
            return None;
        }
    }
    let token = &before[at_index + 1..];
    if token.starts_with('{') || token.chars().any(char::is_whitespace) {
        return None;
    }
    let range = at_index..cursor;
    if let Some(rest) = token.strip_prefix("template:") {
        return Some(AtTrigger {
            kind: AtTriggerKind::Templates,
            query: rest.to_owned(),
            range,
        });
    }
    if let Some(rest) = token.strip_prefix("canvas:") {
        return Some(AtTrigger {
            kind: AtTriggerKind::Canvas,
            query: rest.to_owned(),
            range,
        });
    }
    if let Some(rest) = token.strip_prefix("asset:") {
        return Some(AtTrigger {
            kind: AtTriggerKind::Assets,
            query: rest.to_owned(),
            range,
        });
    }
    if token.contains(':') {
        return None;
    }
    Some(AtTrigger {
        kind: AtTriggerKind::Unified,
        query: token.to_owned(),
        range,
    })
}

pub(crate) fn parse_slash_trigger(text: &str, cursor: usize) -> Option<SlashTrigger> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let before = &text[..cursor];
    let slash_index = before.rfind('/')?;
    if !before[..slash_index].chars().all(char::is_whitespace) {
        return None;
    }
    let token = &before[slash_index + 1..];
    if token.chars().any(char::is_whitespace) {
        return None;
    }
    let query = token.strip_prefix("skill:").unwrap_or(token).to_owned();
    Some(SlashTrigger {
        query,
        range: slash_index..cursor,
    })
}

const UNIFIED_CATEGORY_SLOTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MentionSurface {
    Composer,
    PromptHelp,
}

pub(crate) fn matches_template(
    templates: &[app::TemplateEntry],
    query: &str,
) -> Vec<MentionCandidate> {
    let search = SearchQuery::new(query);
    if search.is_empty() {
        return templates
            .iter()
            .map(MentionCandidate::from_template)
            .collect();
    }
    let mut matcher = SearchMatcher::new();
    let mut matched = Vec::new();
    for (index, entry) in templates.iter().enumerate() {
        let candidate = MentionCandidate::from_template(entry);
        let id = entry.id().to_owned();
        let aliases = vec![id.clone(), entry.display_name().to_owned()];
        let detail = if candidate.preview() == entry.description() {
            candidate.preview().to_owned()
        } else {
            format!("{}\n{}", candidate.preview(), entry.description())
        };
        let forms =
            SearchForms::for_candidate(candidate.label(), &aliases, &id, Some(detail.as_str()));
        if let Some(result) = matcher.match_forms(&forms, &search) {
            matched.push((
                result.score(),
                index,
                candidate.with_match(result.label_ranges().to_vec(), result.pinyin_only()),
            ));
        }
    }
    matched.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    matched
        .into_iter()
        .map(|(_, _, candidate)| candidate)
        .collect()
}

pub(crate) fn matches_plugin_command(
    commands: &[PluginCommand],
    query: &str,
) -> Vec<MentionCandidate> {
    let search = SearchQuery::new(query);
    if search.is_empty() {
        return commands
            .iter()
            .map(|command| {
                MentionCandidate::from_plugin_command(
                    command.label.clone(),
                    command.command.clone(),
                    command.description.clone(),
                    command.plugin_name.clone(),
                )
            })
            .collect();
    }
    let mut matcher = SearchMatcher::new();
    let mut matched = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let candidate = MentionCandidate::from_plugin_command(
            command.label.clone(),
            command.command.clone(),
            command.description.clone(),
            command.plugin_name.clone(),
        );
        let aliases = vec![
            command.command.clone(),
            command.short_name.clone(),
            command.name.clone(),
            command.plugin_name.clone(),
        ];
        let detail = if candidate.preview() == command.description.as_str() {
            candidate.preview().to_owned()
        } else {
            format!("{}\n{}", candidate.preview(), command.description)
        };
        let forms = SearchForms::for_candidate(
            candidate.label(),
            &aliases,
            &command.command,
            Some(detail.as_str()),
        );
        if let Some(result) = matcher.match_forms(&forms, &search) {
            matched.push((
                result.score(),
                index,
                candidate.with_match(result.label_ranges().to_vec(), result.pinyin_only()),
            ));
        }
    }
    matched.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    matched
        .into_iter()
        .map(|(_, _, candidate)| candidate)
        .collect()
}

pub(crate) fn matches_skill(skills: &[app::SkillEntry], query: &str) -> Vec<MentionCandidate> {
    let search = SearchQuery::new(query);
    let candidates = skills
        .iter()
        .filter(|entry| !entry.name.starts_with("protocol/"));
    if search.is_empty() {
        return candidates.map(MentionCandidate::from_skill).collect();
    }
    let mut matcher = SearchMatcher::new();
    let mut matched = Vec::new();
    for (index, entry) in candidates.enumerate() {
        let candidate = MentionCandidate::from_skill(entry);
        let aliases = vec![entry.display_name.clone(), entry.name.clone()];
        let detail = if candidate.preview() == entry.description.as_str() {
            candidate.preview().to_owned()
        } else {
            format!("{}\n{}", candidate.preview(), entry.description)
        };
        let forms = SearchForms::for_candidate(
            candidate.label(),
            &aliases,
            &entry.name,
            Some(detail.as_str()),
        );
        if let Some(result) = matcher.match_forms(&forms, &search) {
            matched.push((
                result.score(),
                index,
                candidate.with_match(result.label_ranges().to_vec(), result.pinyin_only()),
            ));
        }
    }
    matched.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    matched
        .into_iter()
        .map(|(_, _, candidate)| candidate)
        .collect()
}

pub(crate) fn unified_candidates(
    surface: MentionSurface,
    symbols: &[MentionCandidate],
    templates: &[MentionCandidate],
    query_empty: bool,
) -> Vec<MentionCandidate> {
    let mut candidates = Vec::new();
    let slots = match surface {
        MentionSurface::Composer => UNIFIED_CATEGORY_SLOTS,
        MentionSurface::PromptHelp => 1,
    };
    if query_empty {
        let budget = MENTION_LIMIT.saturating_sub(slots);
        let symbol_count = symbols.len().min(budget);
        candidates.extend(symbols.iter().take(symbol_count).cloned());
        let template_budget = budget.saturating_sub(symbol_count);
        candidates.extend(templates.iter().take(template_budget).cloned());
        candidates.push(MentionCandidate::category_entry(
            "template",
            t!("agent.mention.group.templates").into_owned(),
            "@template:",
            t!("agent.mention.scope_hint.templates").into_owned(),
        ));
        if matches!(surface, MentionSurface::Composer) {
            candidates.push(MentionCandidate::category_entry(
                "canvas",
                t!("agent.mention.group.canvas").into_owned(),
                "@canvas:",
                t!("agent.mention.scope_hint.canvas").into_owned(),
            ));
            candidates.push(MentionCandidate::category_entry(
                "asset",
                t!("agent.mention.group.assets").into_owned(),
                "@asset:",
                t!("agent.mention.scope_hint.assets").into_owned(),
            ));
        }
    } else {
        let budget = MENTION_LIMIT;
        candidates.extend(symbols.iter().take(budget).cloned());
        let remaining = budget.saturating_sub(candidates.len());
        candidates.extend(templates.iter().take(remaining).cloned());
    }
    candidates
}

pub(crate) fn refinement_acceptance(
    state: &MentionState,
    key: &str,
    shift: bool,
) -> Option<MentionAcceptance> {
    state.refinement(mention_refinement_marker(key, shift)?)
}

pub(crate) fn scope_breadcrumb(scope: &app::MentionScope) -> SharedString {
    match scope {
        app::MentionScope::Templates => {
            SharedString::from(t!("agent.mention.group.templates").into_owned())
        }
        app::MentionScope::ProjectCanvases => {
            SharedString::from(t!("agent.mention.group.canvas").into_owned())
        }
        app::MentionScope::CanvasFile { path } => SharedString::from(format!(
            "{} / {}",
            t!("agent.mention.group.canvas"),
            path.as_str()
        )),
        app::MentionScope::Assets { directory } => {
            if directory.as_str().is_empty() {
                SharedString::from(t!("agent.mention.group.assets").into_owned())
            } else {
                SharedString::from(format!(
                    "{} / {}",
                    t!("agent.mention.group.assets"),
                    directory.as_str()
                ))
            }
        }
        _ => SharedString::from(t!("doc.mention.title").into_owned()),
    }
}

pub(crate) fn pending_mention_for_template(entry: &app::TemplateEntry) -> PendingMention {
    let key = format!("template:{}", entry.id());
    let label = if entry.scope() == app::TemplateScope::Builtin {
        builtin_template_name(entry.id(), entry.display_name())
    } else {
        entry.display_name().to_owned()
    };
    PendingMention {
        key,
        label,
        reference: Some(app::MentionCandidateRef::Template {
            id: entry.id().to_owned(),
            kind: entry.kind(),
            scope: entry.scope(),
        }),
        template_kind: Some(entry.kind()),
        default_source: None,
        restored: None,
    }
}

pub(crate) fn pending_mention_from_candidate(candidate: &MentionCandidate) -> Option<PendingMention> {
    match candidate.kind().clone() {
        MentionCandidateKind::Template { id, kind, scope } => Some(PendingMention {
            key: format!("template:{id}"),
            label: candidate.label().to_owned(),
            reference: Some(app::MentionCandidateRef::Template { id, kind, scope }),
            template_kind: Some(kind),
            default_source: None,
            restored: None,
        }),
        MentionCandidateKind::CanvasOutput { reference }
        | MentionCandidateKind::AssetFile { reference } => Some(PendingMention {
            key: candidate.address().to_owned(),
            label: candidate.label().to_owned(),
            reference: Some(reference),
            template_kind: None,
            default_source: None,
            restored: None,
        }),
        MentionCandidateKind::Symbol(_)
        | MentionCandidateKind::Category { .. }
        | MentionCandidateKind::Skill { .. }
        | MentionCandidateKind::PluginCommand { .. }
        | MentionCandidateKind::CanvasFile { .. }
        | MentionCandidateKind::CanvasImage { .. }
        | MentionCandidateKind::AssetDirectory { .. } => None,
    }
}

pub(crate) enum MentionPickOutcome {
    Reference,
    Pending,
    ScopeChanged,
    CanvasFile(app::WorkspacePath),
    AssetDirectory(app::AssetPath),
}

pub(crate) fn apply_mention_candidate(
    mention: &mut MentionState,
    pending: &mut Vec<PendingMention>,
    editor: &gpui_kit::Entity<rich_text::RichTextEditor>,
    snapshot: Option<&app::SemanticSnapshot>,
    index: Option<usize>,
    record_recent: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<MentionPickOutcome> {
    if let Some(index) = index {
        mention.select(index);
    }
    let candidate = mention.selected()?.clone();
    if record_recent
        && !matches!(
            candidate.kind(),
            MentionCandidateKind::Category { .. }
                | MentionCandidateKind::Skill { .. }
                | MentionCandidateKind::PluginCommand { .. }
                | MentionCandidateKind::CanvasFile { .. }
                | MentionCandidateKind::AssetDirectory { .. }
        )
        && let Some(snapshot) = snapshot
    {
        record_recent_mention(snapshot.project_id(), candidate.address());
    }
    let range = mention.range().clone();
    let outcome = match candidate.kind().clone() {
        MentionCandidateKind::Symbol(_)
        | MentionCandidateKind::CanvasImage { .. }
        | MentionCandidateKind::Skill { .. }
        | MentionCandidateKind::PluginCommand { .. } => {
            let acceptance = mention.acceptance()?;
            match apply_mention(editor, &acceptance, window, cx) {
                Ok(()) => MentionPickOutcome::Reference,
                Err(error) => {
                    logging::warn!(reason = ?error, "composer reference insertion refused");
                    return None;
                }
            }
        }
        MentionCandidateKind::Category { scope } => {
            let replacement = format!("@{scope}:");
            if let Err(error) = editor.update(cx, |editor, cx| {
                editor.replace_caret_source_range(range, &replacement, window, cx)
            }) {
                logging::warn!(reason = ?error, "composer scope insertion refused");
                return None;
            }
            MentionPickOutcome::ScopeChanged
        }
        MentionCandidateKind::CanvasFile { path } => {
            if let Err(error) = editor.update(cx, |editor, cx| {
                editor.replace_caret_source_range(range, "@canvas:", window, cx)
            }) {
                logging::warn!(reason = ?error, "composer canvas drilldown refused");
                return None;
            }
            MentionPickOutcome::CanvasFile(path)
        }
        MentionCandidateKind::AssetDirectory { path } => {
            if let Err(error) = editor.update(cx, |editor, cx| {
                editor.replace_caret_source_range(range, "@asset:", window, cx)
            }) {
                logging::warn!(reason = ?error, "composer asset drilldown refused");
                return None;
            }
            MentionPickOutcome::AssetDirectory(path)
        }
        MentionCandidateKind::Template { .. }
        | MentionCandidateKind::CanvasOutput { .. }
        | MentionCandidateKind::AssetFile { .. } => {
            if let Err(error) = editor.update(cx, |editor, cx| {
                editor.replace_caret_source_range(range, "", window, cx)
            }) {
                logging::warn!(reason = ?error, "composer mention trigger clear refused");
                return None;
            }
            let pending_mention = pending_mention_from_candidate(&candidate)?;
            push_pending_mention(pending, pending_mention);
            MentionPickOutcome::Pending
        }
    };
    Some(outcome)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MentionKeyAction {
    Consumed,
    Escape {
        restore: Option<MentionAcceptance>,
    },
    AcceptSelected,
    Refine(MentionAcceptance),
    StepBack(MentionAcceptance),
    Unhandled,
}

pub(crate) fn active_mention_key_action(
    mention: &mut MentionState,
    key: &str,
    shift: bool,
    window: &Window,
    cx: &App,
) -> MentionKeyAction {
    if key == "up" {
        mention.move_up();
        return MentionKeyAction::Consumed;
    }
    if key == "down" {
        mention.move_down();
        return MentionKeyAction::Consumed;
    }
    if key == "pageup" {
        mention.move_page_up(mention_page_size(window, cx));
        return MentionKeyAction::Consumed;
    }
    if key == "pagedown" {
        mention.move_page_down(mention_page_size(window, cx));
        return MentionKeyAction::Consumed;
    }
    if key == "home" {
        mention.move_to_first();
        return MentionKeyAction::Consumed;
    }
    if key == "end" {
        mention.move_to_last();
        return MentionKeyAction::Consumed;
    }
    if key == "escape" {
        let restore = mention.escape_restore();
        return MentionKeyAction::Escape { restore };
    }
    if key == "enter" || key == "tab" {
        return MentionKeyAction::AcceptSelected;
    }
    if key == "right" {
        let kind = mention.selected().map(|candidate| candidate.kind().clone());
        return match kind {
            Some(MentionCandidateKind::Symbol(_)) => {
                let has_children = mention
                    .selected()
                    .is_some_and(|candidate| candidate.child_count() > 0);
                if has_children && let Some(acceptance) = mention.refinement('/') {
                    MentionKeyAction::Refine(acceptance)
                } else {
                    MentionKeyAction::Unhandled
                }
            }
            Some(
                MentionCandidateKind::Category { .. }
                | MentionCandidateKind::CanvasFile { .. }
                | MentionCandidateKind::AssetDirectory { .. },
            ) => MentionKeyAction::AcceptSelected,
            _ => MentionKeyAction::Unhandled,
        };
    }
    if key == "left" {
        if mention.can_step_back_on_left()
            && let Some(acceptance) = mention.step_back()
        {
            return MentionKeyAction::StepBack(acceptance);
        }
        return MentionKeyAction::Unhandled;
    }
    if mention_refinement_marker(key, shift).is_some() {
        if let Some(acceptance) = refinement_acceptance(mention, key, shift) {
            return MentionKeyAction::Refine(acceptance);
        }
        if mention
            .selected()
            .is_some_and(|candidate| matches!(candidate.kind(), MentionCandidateKind::Symbol(_)))
        {
            return MentionKeyAction::Consumed;
        }
    }
    MentionKeyAction::Unhandled
}

pub(crate) fn render_pending_mention_tray<T: 'static>(
    id_prefix: &'static str,
    pending: &[PendingMention],
    cx: &mut Context<T>,
    on_remove: impl Fn(&mut T, &str, &mut Context<T>) + 'static,
    on_preview: Option<Rc<dyn Fn(&mut T, &str, &mut Context<T>)>>,
) -> Option<AnyElement> {
    if pending.is_empty() {
        return None;
    }
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let secondary = theme.colors.text.secondary;
    let muted = theme.colors.text.muted;
    let on_remove = Rc::new(on_remove);
    Some(
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_1()
            .children(pending.iter().map(|item| {
                let icon = match item.reference.as_ref() {
                    Some(app::MentionCandidateRef::Template { .. }) => concept(Concept::Document),
                    Some(app::MentionCandidateRef::CanvasOutput { .. })
                    | Some(app::MentionCandidateRef::CanvasFile { .. }) => concept(Concept::Canvas),
                    Some(app::MentionCandidateRef::AssetFile { .. })
                    | Some(app::MentionCandidateRef::AssetDirectory { .. }) => {
                        concept(Concept::AssetLibrary)
                    }
                    Some(_) => concept(Concept::Document),
                    None => match item.restored.as_ref().map(|mention| &mention.source) {
                        Some(app::MentionSource::Canvas { .. }) => concept(Concept::Canvas),
                        Some(app::MentionSource::Asset { .. }) => concept(Concept::AssetLibrary),
                        Some(app::MentionSource::Template { .. }) => concept(Concept::Document),
                        None => concept(Concept::Personalization),
                    },
                };
                let kind_badge = item.template_kind.map(|kind| match kind {
                    app::TemplateKind::Drafting => {
                        t!("file_tree.template.kind.drafting").into_owned()
                    }
                    app::TemplateKind::Fragment => {
                        t!("file_tree.template.kind.fragment").into_owned()
                    }
                });
                let remove_key = item.key.clone();
                let remove_label =
                    t!("agent.mention.remove", label = item.label.as_str()).into_owned();
                let template_id = match item.reference.as_ref() {
                    Some(app::MentionCandidateRef::Template { id, .. }) => Some(id.clone()),
                    _ => None,
                };
                let label_el = h_flex()
                    .items_center()
                    .gap_1()
                    .child(Icon::new(icon).with_size(Size::XSmall))
                    .child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(secondary)
                            .child(SharedString::from(item.label.clone())),
                    )
                    .when_some(kind_badge, |row, badge| {
                        row.child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(muted)
                                .child(SharedString::from(badge)),
                        )
                    });
                let body: AnyElement = match (template_id, on_preview.as_ref()) {
                    (Some(id), Some(handler)) => {
                        let handler = handler.clone();
                        action_button_sized(
                            ElementId::Name(format!("{id_prefix}-mention-open-{}", item.key).into()),
                            true,
                            Size::Small,
                            cx,
                        )
                        .ghost()
                        .p_0()
                        .accessibility_label(item.label.clone())
                        .on_click(cx.listener(move |this: &mut T, _, _, cx| {
                            handler(this, &id, cx);
                        }))
                        .child(label_el)
                        .into_any_element()
                    }
                    _ => label_el.into_any_element(),
                };
                let on_remove_handler = on_remove.clone();
                Tag::new().outline().with_size(Size::Small).child(
                    h_flex()
                        .id(ElementId::Name(
                            format!("{id_prefix}-mention-chip-{}", item.key).into(),
                        ))
                        .items_center()
                        .gap_1()
                        .test_support()
                        .child(body)
                        .child(
                            IconButton::new(
                                ElementId::Name(
                                    format!("{id_prefix}-mention-remove-{}", item.key).into(),
                                ),
                                Icon::new(concept(Concept::Close)),
                                remove_label,
                            )
                            .with_size(Size::Small)
                            .on_click(cx.listener(move |this: &mut T, _, _, cx| {
                                on_remove_handler(this, &remove_key, cx);
                            })),
                        ),
                )
            }))
            .into_any_element(),
    )
}

#[derive(Clone)]
pub(crate) struct ComposerAccessory {
    pub(crate) plugin: app::PluginId,
    pub(crate) descriptor: app::AssistantSurfaceDescriptor,
    pub(crate) view: Option<app::AssistantSurfaceView>,
    pub(crate) inputs: HashMap<String, Entity<InputState>>,
    pub(crate) loading: bool,
    pub(crate) error: Option<SharedString>,
    pub(crate) on_event: plugin_ui::PluginUiEventSink,
    pub(crate) on_retry: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub struct Composer {
    app_state: Option<Entity<AppState>>,
    input: Option<Entity<RichTextEditor>>,
    mention: MentionState,
    snapshot: Option<Arc<app::SemanticSnapshot>>,
    templates: Vec<app::TemplateEntry>,
    skills: Vec<app::SkillEntry>,
    plugin_commands: Vec<PluginCommand>,
    assistant_accessories: Vec<ComposerAccessory>,
    pending_mentions: Vec<PendingMention>,
    active_scope: Option<app::MentionScope>,
    mention_request_id: u64,
    mention_context: Option<MentionContext>,
    remote_request: Option<RemoteMentionRequest>,
    running: bool,
    stopping: bool,
    plugin_processing: bool,
    command_running: bool,
    pending_command: Option<PendingCommand>,
    models: Vec<ComposerModel>,
    selected_model: Option<usize>,
    default_thinking_level: Option<app::ThinkingLevel>,
    approval_policy: app::AgentApprovalPolicy,
    context_usage: Option<app::ContextUsage>,
    session_context_limit: app::ContextLimit,
    input_height: Option<Pixels>,
    input_scroll: ScrollHandle,
    toolbar_width: Option<Pixels>,
    _input_subscription: Option<Subscription>,
    _input_observation: Option<Subscription>,
}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
                logging::warn!(reason = ?error, "composer editor unavailable");
                None
            }
        };
        let input_subscription = input.as_ref().map(|input| {
            cx.subscribe_in(
                input,
                window,
                |_, editor, event: &EditorEvent, window, cx| match event {
                    EditorEvent::Changed => {
                        let composer = cx.weak_entity();
                        cx.defer(move |cx| {
                            if let Some(composer) = composer.upgrade() {
                                composer.update(cx, |composer, cx| {
                                    composer.refresh_mention(cx);
                                    cx.notify();
                                });
                            }
                        });
                    }
                    EditorEvent::ReferenceActivated(source) => {
                        cx.emit(ComposerEvent::ReferenceActivated(source.clone()));
                    }
                    EditorEvent::ReferenceJumpRequested(source) => {
                        cx.emit(ComposerEvent::ReferenceJumpRequested(source.clone()));
                    }
                    EditorEvent::PasteRequested { text, .. } => {
                        if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                            let editor = editor.clone();
                            let text = text.clone();
                            window.defer(cx, move |window, cx| {
                                if let Err(error) = editor.update(cx, |editor, cx| {
                                    editor.insert_pasted_text(&text, window, cx)
                                }) {
                                    logging::warn!(reason = ?error, "composer paste refused");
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
        Self {
            app_state: None,
            input,
            mention: MentionState::default(),
            snapshot: None,
            templates: Vec::new(),
            skills: Vec::new(),
            plugin_commands: Vec::new(),
            assistant_accessories: Vec::new(),
            pending_mentions: Vec::new(),
            active_scope: None,
            mention_request_id: 0,
            mention_context: None,
            remote_request: None,
            running: false,
            stopping: false,
            plugin_processing: false,
            command_running: false,
            pending_command: None,
            models: Vec::new(),
            selected_model: None,
            default_thinking_level: None,
            approval_policy: app::AgentApprovalPolicy::AskForApproval,
            context_usage: None,
            session_context_limit: app::ContextLimit::Auto,
            input_height: None,
            input_scroll,
            toolbar_width: None,
            _input_subscription: input_subscription,
            _input_observation: input_observation,
        }
    }

    pub(crate) fn set_app_state(&mut self, app_state: Entity<AppState>) {
        self.app_state = Some(app_state);
    }

    pub(crate) fn set_assistant_accessories(
        &mut self,
        accessories: Vec<ComposerAccessory>,
        cx: &mut Context<Self>,
    ) {
        self.assistant_accessories = accessories;
        cx.notify();
    }

    fn mention_scope(&self, cx: &App) -> app::SymbolScope {
        self.app_state
            .as_ref()
            .map_or(app::SymbolScope::Global, |state| {
                state.read(cx).active_canvas_scope()
            })
    }

    pub fn input(&self) -> Option<&Entity<RichTextEditor>> {
        self.input.as_ref()
    }

    pub fn text(&self, cx: &App) -> String {
        self.input
            .as_ref()
            .map(|input| input.read(cx).source_text().to_owned())
            .unwrap_or_default()
    }

    pub fn set_semantic_snapshot(
        &mut self,
        snapshot: Option<Arc<app::SemanticSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    pub(crate) fn refresh_references(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        let snapshot = self.snapshot.clone();
        let scope = self.mention_scope(cx);
        let catalog = snapshot.as_ref().map(|snapshot| {
            let sources = reference_addresses(input.read(cx).source_text());
            reference_catalog_in_scope(snapshot.core(), &scope, &sources, None)
        });
        let project_id = snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id().to_owned());
        input.update(cx, |input, cx| {
            input.set_reference_project(project_id);
            input.set_references(catalog.unwrap_or_default(), cx);
        });
    }

    pub fn set_templates(&mut self, templates: Vec<app::TemplateEntry>, cx: &mut Context<Self>) {
        self.templates = templates;
        self.refresh_mention(cx);
    }

    pub(crate) fn set_skills(&mut self, skills: Vec<app::SkillEntry>, cx: &mut Context<Self>) {
        self.skills = skills;
        let slash_trigger_open = self.input.as_ref().is_some_and(|input| {
            input.read(cx).caret_source().is_some_and(|caret| {
                parse_slash_trigger(caret.text(), caret.offset()).is_some()
            })
        });
        if slash_trigger_open {
            self.refresh_mention(cx);
        }
    }

    pub(crate) fn set_plugin_commands(
        &mut self,
        commands: Vec<app::AssistantCommandView>,
        cx: &mut Context<Self>,
    ) {
        self.plugin_commands = commands.into_iter().map(PluginCommand::from_view).collect();
        let slash_trigger_open = self.input.as_ref().is_some_and(|input| {
            input.read(cx).caret_source().is_some_and(|caret| {
                parse_slash_trigger(caret.text(), caret.offset()).is_some()
            })
        });
        if slash_trigger_open {
            self.refresh_mention(cx);
        }
    }

    pub(crate) fn set_plugin_processing(&mut self, processing: bool, cx: &mut Context<Self>) {
        if self.plugin_processing == processing {
            return;
        }
        self.plugin_processing = processing;
        cx.notify();
    }

    pub(crate) fn apply_plugin_command_result(
        &mut self,
        result: Result<app::AssistantCommandResult, app::AssistantCommandError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effect = plugin_command_effect(result);
        let pending = self.pending_command.take();
        self.command_running = false;
        if let Some(pending) = pending {
            let replacement = match &effect {
                PluginCommandEffect::Clear => Some(String::new()),
                PluginCommandEffect::Replace(text) => Some(text.clone()),
                PluginCommandEffect::Toast(_)
                | PluginCommandEffect::Busy
                | PluginCommandEffect::Unavailable
                | PluginCommandEffect::ArgsTooLong
                | PluginCommandEffect::Error(_) => None,
            };
            if let Some(replacement) = replacement {
                let current = self.text(cx);
                if apply_plugin_command_text(&current, &pending, &replacement).is_some()
                    && let Some(input) = self.input.clone()
                {
                    match input.update(cx, |input, cx| {
                        input.replace_caret_source_range(pending.range.clone(), "", window, cx)
                    }) {
                        Ok(()) => {
                            if !replacement.is_empty()
                                && let Err(error) = input.update(cx, |input, cx| {
                                    input.insert_pasted_text(&replacement, window, cx)
                                })
                            {
                                logging::warn!(
                                    reason = ?error,
                                    "composer command result inserted"
                                );
                            }
                            self.refresh_references(cx);
                            self.refresh_mention(cx);
                            self.focus(window, cx);
                        }
                        Err(error) => {
                            logging::warn!(reason = ?error, "composer command text cleared");
                        }
                    }
                }
            }
        }
        match effect {
            PluginCommandEffect::Toast(text) => {
                Toast::info(text).push(window, cx);
            }
            PluginCommandEffect::Busy => {
                Toast::info(t!("agent.plugin.busy").into_owned()).push(window, cx);
            }
            PluginCommandEffect::Unavailable => {
                Toast::error(t!("agent.plugin.command_unavailable").into_owned()).push(window, cx);
            }
            PluginCommandEffect::ArgsTooLong => {
                Toast::error(t!("agent.plugin.command_args_too_long").into_owned())
                    .push(window, cx);
            }
            PluginCommandEffect::Error(message) => {
                Toast::error(message).push(window, cx);
            }
            PluginCommandEffect::Clear | PluginCommandEffect::Replace(_) => {}
        }
        cx.notify();
    }

    pub(crate) fn reset_command_state(&mut self, cx: &mut Context<Self>) {
        self.command_running = false;
        self.pending_command = None;
        cx.notify();
    }

    pub(crate) fn snapshot_configure_plugin_commands(
        &mut self,
        commands: Vec<PluginCommand>,
        skills: Vec<app::SkillEntry>,
        cx: &mut Context<Self>,
    ) {
        self.plugin_commands = commands;
        self.skills = skills;
        cx.notify();
    }

    pub(crate) fn snapshot_open_slash_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_value("", window, cx);
        if let Some(input) = self.input.clone() {
            if let Err(error) =
                input.update(cx, |input, cx| input.insert_pasted_text("/", window, cx))
            {
                logging::warn!(reason = ?error, "composer snapshot slash text inserted");
            }
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub fn pending_mentions(&self) -> &[PendingMention] {
        &self.pending_mentions
    }

    pub fn attach_template(
        &mut self,
        entry: &app::TemplateEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        push_pending_mention(
            &mut self.pending_mentions,
            pending_mention_for_template(entry),
        );
        self.focus(window, cx);
        cx.notify();
    }

    fn dismiss_mention(&mut self) {
        self.mention_request_id = self.mention_request_id.wrapping_add(1);
        self.mention.clear();
        self.active_scope = None;
        self.mention_context = None;
        self.remote_request = None;
    }

    fn current_mention_context(&self, cx: &App) -> Option<MentionContext> {
        let input = self.input.as_ref()?;
        let caret = input.read(cx).caret_source()?;
        if caret.in_code() {
            return None;
        }
        if let Some(trigger) = parse_slash_trigger(caret.text(), caret.offset()) {
            return Some(MentionContext::Slash(trigger));
        }
        if let Some(trigger) = parse_at_trigger(caret.text(), caret.offset()) {
            return Some(MentionContext::Trigger(trigger));
        }
        let snapshot = self.snapshot.as_ref()?;
        let recency = recent_mentions(snapshot.project_id());
        let scope = self.mention_scope(cx);
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        if result.candidates().is_empty() {
            return None;
        }
        Some(MentionContext::Completion(result.range().clone()))
    }

    fn mention_is_current(&self, cx: &App) -> bool {
        if self.remote_request.is_some() {
            return false;
        }
        match &self.mention_context {
            Some(context) => self.current_mention_context(cx).as_ref() == Some(context),
            None => true,
        }
    }

    fn remove_pending_mention(&mut self, key: &str, cx: &mut Context<Self>) {
        let before = self.pending_mentions.len();
        self.pending_mentions.retain(|item| item.key != key);
        if self.pending_mentions.len() != before {
            cx.notify();
        }
    }

    pub fn clear_pending_mentions(&mut self, cx: &mut Context<Self>) {
        if !self.pending_mentions.is_empty() {
            self.pending_mentions.clear();
            cx.notify();
        }
    }

    pub(crate) fn seed_default_mention(
        &mut self,
        source: impl Into<String>,
        label: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let source = source.into();
        push_pending_mention(
            &mut self.pending_mentions,
            PendingMention {
                key: source.clone(),
                label: label.into(),
                reference: None,
                template_kind: None,
                default_source: Some(source),
                restored: None,
            },
        );
        cx.notify();
    }

    fn has_text(&self, cx: &App) -> bool {
        has_real_input(&self.text(cx), &self.pending_mentions)
    }

    pub fn apply_remote_mentions(
        &mut self,
        request_id: u64,
        items: Vec<app::MentionCandidate>,
        cx: &mut Context<Self>,
    ) {
        if request_id != self.mention_request_id {
            return;
        }
        let Some(remote) = self.remote_request.clone() else {
            return;
        };
        if self.active_scope.as_ref() != Some(&remote.scope) {
            return;
        }
        let current = self.current_mention_context(cx);
        if current != Some(MentionContext::Trigger(remote.trigger.clone())) {
            return;
        }
        let query = SearchQuery::new(&remote.trigger.query);
        let mut matcher = SearchMatcher::new();
        let candidates: Vec<MentionCandidate> = items
            .iter()
            .filter_map(|item| {
                let candidate = MentionCandidate::from_app_candidate(item)?;
                if query.is_empty() {
                    return Some(candidate);
                }
                let mut aliases = vec![candidate.address().to_owned()];
                if let Some(detail) = item.detail() {
                    aliases.push(detail.to_owned());
                }
                let forms = SearchForms::for_candidate(
                    candidate.label(),
                    &aliases,
                    candidate.address(),
                    Some(candidate.preview()),
                );
                Some(match matcher.match_forms(&forms, &query) {
                    Some(result) => {
                        candidate.with_match(result.label_ranges().to_vec(), result.pinyin_only())
                    }
                    None => candidate,
                })
            })
            .collect();
        let breadcrumb = self.active_scope.as_ref().map(scope_breadcrumb);
        if candidates.is_empty() {
            self.mention.clear();
            self.mention_context = None;
        } else {
            self.mention.refresh_with_breadcrumb(
                candidates,
                remote.trigger.range.clone(),
                breadcrumb,
            );
            self.mention_context = Some(MentionContext::Trigger(remote.trigger));
        }
        self.remote_request = None;
        cx.notify();
    }

    fn request_remote_mentions(
        &mut self,
        trigger: &AtTrigger,
        scope: app::MentionScope,
        cx: &mut Context<Self>,
    ) {
        self.mention_request_id = self.mention_request_id.wrapping_add(1);
        self.mention.clear();
        self.mention_context = None;
        self.remote_request = Some(RemoteMentionRequest {
            trigger: trigger.clone(),
            scope: scope.clone(),
        });
        let request_id = self.mention_request_id;
        cx.emit(ComposerEvent::QueryMentions {
            request_id,
            scope,
            text: trigger.query.clone(),
        });
        cx.notify();
    }

    fn refresh_mention(&mut self, cx: &mut Context<Self>) {
        let mention_scope = self.mention_scope(cx);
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
        self.remote_request = None;
        if let Some(trigger) = parse_slash_trigger(caret.text(), caret.offset()) {
            self.mention_request_id = self.mention_request_id.wrapping_add(1);
            self.active_scope = None;
            let skills_only = caret
                .text()
                .get(trigger.range.clone())
                .is_some_and(|token| token.starts_with("/skill:"));
            let mut candidates = matches_skill(&self.skills, &trigger.query);
            let command_candidates = if skills_only {
                Vec::new()
            } else {
                matches_plugin_command(&self.plugin_commands, &trigger.query)
            };
            let has_commands = !command_candidates.is_empty();
            candidates.extend(command_candidates);
            if candidates.is_empty() {
                self.dismiss_mention();
            } else {
                let breadcrumb = if has_commands {
                    t!("agent.mention.scope.skills_and_commands")
                } else {
                    t!("agent.mention.scope.skills")
                };
                self.mention.refresh_with_breadcrumb(
                    candidates,
                    trigger.range.clone(),
                    Some(breadcrumb.into_owned().into()),
                );
                self.mention_context = Some(MentionContext::Slash(trigger));
            }
            cx.notify();
            return;
        }
        if let Some(trigger) = parse_at_trigger(caret.text(), caret.offset()) {
            match trigger.kind {
                AtTriggerKind::Templates => {
                    self.mention_request_id = self.mention_request_id.wrapping_add(1);
                    self.active_scope = Some(app::MentionScope::Templates);
                    let candidates = matches_template(&self.templates, &trigger.query);
                    if candidates.is_empty() {
                        self.dismiss_mention();
                    } else {
                        self.mention.refresh_with_breadcrumb(
                            candidates,
                            trigger.range.clone(),
                            Some(scope_breadcrumb(&app::MentionScope::Templates)),
                        );
                        self.mention_context = Some(MentionContext::Trigger(trigger));
                    }
                    cx.notify();
                    return;
                }
                AtTriggerKind::Canvas => {
                    let scope = match &self.active_scope {
                        Some(app::MentionScope::CanvasFile { path }) => {
                            app::MentionScope::CanvasFile { path: path.clone() }
                        }
                        _ => app::MentionScope::ProjectCanvases,
                    };
                    self.active_scope = Some(scope.clone());
                    self.request_remote_mentions(&trigger, scope, cx);
                    return;
                }
                AtTriggerKind::Assets => {
                    let scope = match &self.active_scope {
                        Some(app::MentionScope::Assets { directory }) => {
                            app::MentionScope::Assets {
                                directory: directory.clone(),
                            }
                        }
                        _ => app::MentionScope::Assets {
                            directory: app::AssetPath::root(),
                        },
                    };
                    self.active_scope = Some(scope.clone());
                    self.request_remote_mentions(&trigger, scope, cx);
                    return;
                }
                AtTriggerKind::Unified => {
                    self.mention_request_id = self.mention_request_id.wrapping_add(1);
                    self.active_scope = None;
                    let result = self.snapshot.as_ref().map(|snapshot| {
                        let recency = recent_mentions(snapshot.project_id());
                        completion_with_recency_in_scope(
                            snapshot.core(),
                            &mention_scope,
                            caret.text(),
                            caret.offset(),
                            &recency,
                        )
                    });
                    let symbols = result
                        .as_ref()
                        .map(|result| {
                            let candidates = result.candidates().to_vec();
                            match self.snapshot.as_ref() {
                                Some(snapshot) => {
                                    with_description_only(snapshot.core(), candidates)
                                }
                                None => candidates,
                            }
                        })
                        .unwrap_or_default();
                    let template_matches = matches_template(&self.templates, &trigger.query);
                    let candidates = unified_candidates(
                        MentionSurface::Composer,
                        &symbols,
                        &template_matches,
                        trigger.query.is_empty(),
                    );
                    if candidates.is_empty() {
                        self.mention.clear();
                        self.mention_context = None;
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
                        self.mention_context = Some(MentionContext::Trigger(trigger));
                    }
                    cx.notify();
                    return;
                }
            }
        }
        self.mention_request_id = self.mention_request_id.wrapping_add(1);
        self.active_scope = None;
        let Some(snapshot) = self.snapshot.clone() else {
            self.mention.clear();
            self.mention_context = None;
            cx.notify();
            return;
        };
        let recency = recent_mentions(snapshot.project_id());
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &mention_scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        if result.candidates().is_empty() {
            self.mention.clear();
            self.mention_context = None;
        } else {
            let candidates = with_description_only(snapshot.core(), result.candidates().to_vec());
            self.mention.refresh_with_navigation(
                candidates,
                result.range().clone(),
                result.breadcrumb().cloned(),
                result.step_back(),
                result.can_step_back_on_left(),
            );
            self.mention_context = Some(MentionContext::Completion(result.range().clone()));
        }
        cx.notify();
    }

    fn apply_mention(
        &mut self,
        acceptance: MentionAcceptance,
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
        if let Err(error) = apply_mention(&input, &acceptance, window, cx) {
            logging::warn!(reason = ?error, "composer reference insertion refused");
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
        if let Some(index) = index {
            self.mention.select(index);
        }
        let selected_skill = self.mention.selected().is_some_and(|candidate| {
            matches!(
                candidate.kind(),
                MentionCandidateKind::Skill { .. } | MentionCandidateKind::PluginCommand { .. }
            )
        });
        if selected_skill {
            let Some(acceptance) = self.mention.acceptance() else {
                self.dismiss_mention();
                cx.notify();
                return;
            };
            if let Err(error) = apply_mention(&input, &acceptance, window, cx) {
                logging::warn!(reason = ?error, "composer skill insertion refused");
                self.dismiss_mention();
                cx.notify();
                return;
            }
            self.dismiss_mention();
            self.focus(window, cx);
            cx.notify();
            return;
        }
        let snapshot = self.snapshot.clone();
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
            Some(MentionPickOutcome::CanvasFile(path)) => {
                self.active_scope = Some(app::MentionScope::CanvasFile { path });
                self.refresh_mention(cx);
            }
            Some(MentionPickOutcome::AssetDirectory(path)) => {
                self.active_scope = Some(app::MentionScope::Assets { directory: path });
                self.refresh_mention(cx);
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
                    self.apply_mention(acceptance, window, cx);
                }
            }
            Some(_) => self.accept_selected_mention(index, window, cx),
            None => {}
        }
    }

    fn step_back_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(acceptance) = self.mention.step_back() {
            self.apply_mention(acceptance, window, cx);
        }
    }

    fn drop_reference(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = insert_reference(&input, address, window, cx) {
            logging::warn!(reason = ?error, "composer reference drop refused");
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
        self.focus(window, cx);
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
                    if let Some(restore) = restore {
                        if self.mention_is_current(cx)
                            && let Some(input) = self.input.clone()
                            && let Err(error) = apply_mention(&input, &restore, window, cx)
                        {
                            logging::warn!(reason = ?error, "composer mention restore refused");
                        }
                        self.refresh_references(cx);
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
                    self.apply_mention(acceptance, window, cx);
                    return true;
                }
                MentionKeyAction::Unhandled => {}
            }
        }
        if !self.mention.is_active()
            && !self
                .input
                .as_ref()
                .is_some_and(|input| input.read(cx).is_composing())
            && let Some(marker) = mention_refinement_marker(key, shift)
            && let Some(input) = self.input.clone()
            && let Some(caret) = input.read(cx).caret_source()
            && !caret.in_code()
            && let Some(snapshot) = self.snapshot.clone()
            && let Some(reopened) = reopen_closed_chip_for_refinement_in_scope(
                snapshot.core(),
                &self.mention_scope(cx),
                caret.text(),
                caret.offset(),
                marker,
            )
        {
            self.mention
                .set_reopen_restore(reopened.restore_start(), reopened.restore_text().to_owned());
            let acceptance = reopened.acceptance().clone();
            self.apply_mention(acceptance, window, cx);
            return true;
        }
        if key != "enter" {
            return false;
        }
        if let Some(input) = self.input.as_ref()
            && let Some(source) = input.read(cx).selected_reference_source()
        {
            cx.emit(ComposerEvent::ReferenceActivated(source));
            return true;
        }
        let empty = !self.has_text(cx);
        match enter_action(shift, false, empty) {
            EnterAction::Send => {
                self.submit(window, cx);
                true
            }
            EnterAction::InsertNewline | EnterAction::Ignore => false,
        }
    }

    pub fn value(&self, cx: &App) -> SharedString {
        SharedString::from(self.text(cx))
    }

    pub fn set_value(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_mention();
        let text = text.into();
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = input.update(cx, |input, cx| input.set_source_text(&text, window, cx)) {
            logging::warn!(reason = ?error, "composer text replaced");
        }
        self.refresh_references(cx);
    }

    pub(crate) fn has_real_input(&self, cx: &App) -> bool {
        self.has_text(cx)
    }

    pub(crate) fn replace_draft(
        &mut self,
        text: &str,
        mentions: Vec<PendingMention>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_mentions = mentions;
        self.set_value(escape_backslashes(text), window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn clear_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_mentions.clear();
        self.set_value("", window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub fn restore_draft(
        &mut self,
        text: String,
        mentions: Vec<PendingMention>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() && mentions.is_empty() {
            return;
        }
        let text = escape_backslashes(&text);
        let current = self.text(cx);
        let restored = if current.trim().is_empty() {
            text
        } else {
            format!("{current}\n\n{text}")
        };
        self.set_value(restored, window, cx);
        for mention in mentions {
            push_pending_mention(&mut self.pending_mentions, mention);
        }
        self.focus(window, cx);
        cx.notify();
    }

    pub fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.text(cx);
        let next = if current.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{current} {text}")
        };
        self.set_value(next, window, cx);
        self.focus(window, cx);
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running == running {
            return;
        }
        self.running = running;
        cx.notify();
    }

    pub fn set_stopping(&mut self, stopping: bool, cx: &mut Context<Self>) {
        if self.stopping == stopping {
            return;
        }
        self.stopping = stopping;
        cx.notify();
    }

    pub(crate) fn has_content(&self, cx: &App) -> bool {
        self.has_text(cx)
    }

    pub fn set_models(
        &mut self,
        models: Vec<ComposerModel>,
        preferred_model: Option<(&str, &str)>,
        preferred_efforts: &BTreeMap<String, Option<app::ThinkingLevel>>,
        cx: &mut Context<Self>,
    ) {
        let previous = self
            .selected_model
            .and_then(|index| self.models.get(index))
            .map(|model| {
                (
                    model.selection.provider_id.clone(),
                    model.selection.model_id.clone(),
                )
            });
        self.models = models;
        for model in &mut self.models {
            if let Some(level) = preferred_efforts.get(&model.key()) {
                model.selection.thinking_level =
                    (*level).filter(|level| model.thinking_levels.contains(level));
            }
        }
        let desired = preferred_model
            .map(|(provider_id, model_id)| (provider_id.to_owned(), model_id.to_owned()))
            .or(previous);
        self.selected_model = desired.and_then(|(provider_id, model_id)| {
            self.models.iter().position(|model| {
                model.selection.provider_id == provider_id && model.selection.model_id == model_id
            })
        });
        let supported = self
            .models
            .first()
            .map(|model| model.thinking_levels.as_slice())
            .unwrap_or(&[]);
        let level = preferred_efforts
            .get(AGENT_DEFAULT_MODEL_KEY)
            .copied()
            .unwrap_or(None);
        self.default_thinking_level = level.filter(|level| supported.contains(level));
        self.recalculate_context_usage(cx);
        cx.notify();
    }

    pub fn apply_session_selection(
        &mut self,
        provider_id: Option<&str>,
        model_id: Option<&str>,
        thinking_level: Option<Option<app::ThinkingLevel>>,
        cx: &mut Context<Self>,
    ) {
        if let (Some(provider_id), Some(model_id)) = (provider_id, model_id) {
            self.selected_model = self.models.iter().position(|model| {
                model.selection.provider_id == provider_id && model.selection.model_id == model_id
            });
            if self.selected_model.is_none() {
                self.recalculate_context_usage(cx);
                cx.notify();
                return;
            }
        } else {
            self.selected_model = None;
        }
        if let Some(level) = thinking_level {
            self.assign_thinking_level(level);
        }
        self.recalculate_context_usage(cx);
        cx.notify();
    }

    pub fn apply_preferred_selection(
        &mut self,
        preferred_model: Option<(&str, &str)>,
        preferred_efforts: &BTreeMap<String, Option<app::ThinkingLevel>>,
        cx: &mut Context<Self>,
    ) {
        for model in &mut self.models {
            model.selection.thinking_level = preferred_efforts
                .get(&model.key())
                .copied()
                .flatten()
                .filter(|level| model.thinking_levels.contains(level));
        }
        let selected = preferred_model.and_then(|(provider_id, model_id)| {
            self.models
                .iter()
                .any(|model| {
                    model.selection.provider_id == provider_id
                        && model.selection.model_id == model_id
                })
                .then_some((provider_id, model_id))
        });
        let key = selected
            .map(|(provider_id, model_id)| agent_model_key(provider_id, model_id))
            .unwrap_or_else(|| AGENT_DEFAULT_MODEL_KEY.to_owned());
        let level = preferred_efforts.get(&key).copied().unwrap_or(None);
        self.apply_session_selection(
            selected.map(|(provider_id, _)| provider_id),
            selected.map(|(_, model_id)| model_id),
            Some(level),
            cx,
        );
    }

    fn assign_thinking_level(&mut self, level: Option<app::ThinkingLevel>) -> bool {
        match self.selected_model {
            Some(index) => match self.models.get_mut(index) {
                Some(model) => {
                    let level = level.filter(|level| model.thinking_levels.contains(level));
                    model.selection.thinking_level = level;
                    true
                }
                None => false,
            },
            None => {
                let supported = self
                    .models
                    .first()
                    .map(|model| model.thinking_levels.as_slice())
                    .unwrap_or(&[]);
                self.default_thinking_level = level.filter(|level| supported.contains(level));
                true
            }
        }
    }

    pub fn approval_policy(&self) -> app::AgentApprovalPolicy {
        self.approval_policy
    }

    pub fn set_approval_policy(
        &mut self,
        policy: app::AgentApprovalPolicy,
        cx: &mut Context<Self>,
    ) {
        if self.approval_policy == policy {
            return;
        }
        self.approval_policy = policy;
        cx.notify();
    }

    fn select_approval_policy(&mut self, policy: app::AgentApprovalPolicy, cx: &mut Context<Self>) {
        if self.approval_policy == policy {
            return;
        }
        self.approval_policy = policy;
        cx.emit(ComposerEvent::ApprovalPolicyChanged(policy));
        cx.notify();
    }

    pub fn set_context_usage(&mut self, usage: Option<app::ContextUsage>, cx: &mut Context<Self>) {
        if let Some(usage) = &usage {
            self.session_context_limit = usage.session_context_limit;
        }
        self.context_usage = usage;
        self.recalculate_context_usage(cx);
        cx.notify();
    }

    pub fn set_session_context_limit(
        &mut self,
        limit: app::ContextLimit,
        cx: &mut Context<Self>,
    ) {
        if self.session_context_limit == limit {
            self.recalculate_context_usage(cx);
            return;
        }
        self.session_context_limit = limit;
        self.recalculate_context_usage(cx);
        cx.notify();
    }

    fn active_model(&self) -> Option<&ComposerModel> {
        self.selected_model
            .and_then(|index| self.models.get(index))
            .or_else(|| self.models.first())
    }

    fn context_model_window(&self) -> u64 {
        self.active_model()
            .map(|model| model.selection.context_window)
            .or_else(|| {
                self.context_usage
                    .as_ref()
                    .map(|usage| usage.model_context_window)
            })
            .unwrap_or(0)
    }

    fn recalculate_context_usage(&mut self, _cx: &mut Context<Self>) {
        let Some(usage) = self.context_usage.clone() else {
            return;
        };
        let Some((model_context_window, max_output_tokens)) = self
            .active_model()
            .map(|model| (model.selection.context_window, model.selection.max_output_tokens))
        else {
            return;
        };
        let updated = usage.recalculated(
            model_context_window,
            max_output_tokens,
            self.session_context_limit,
        );
        if updated != usage {
            self.context_usage = Some(updated);
        }
    }

    fn select_context_limit(&mut self, limit: app::ContextLimit, cx: &mut Context<Self>) {
        if self.session_context_limit == limit {
            return;
        }
        self.session_context_limit = limit;
        self.recalculate_context_usage(cx);
        cx.emit(ComposerEvent::ContextLimitChanged(limit));
        cx.notify();
    }

    fn select_model(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(selection) = self.models.get(index).map(|model| {
            (
                model.selection.provider_id.clone(),
                model.selection.model_id.clone(),
            )
        }) else {
            return;
        };
        self.selected_model = Some(index);
        self.recalculate_context_usage(cx);
        cx.emit(ComposerEvent::ModelChanged {
            selection: Some(selection),
        });
        cx.notify();
    }

    fn select_default_model(&mut self, cx: &mut Context<Self>) {
        if self.selected_model.take().is_some() {
            self.recalculate_context_usage(cx);
            cx.emit(ComposerEvent::ModelChanged { selection: None });
            cx.notify();
        }
    }

    fn select_reasoning_level(
        &mut self,
        level: Option<app::ThinkingLevel>,
        cx: &mut Context<Self>,
    ) {
        let model_key = match self.selected_model {
            Some(index) => match self.models.get(index) {
                Some(model) => model.key(),
                None => return,
            },
            None => AGENT_DEFAULT_MODEL_KEY.to_owned(),
        };
        if self.assign_thinking_level(level) {
            cx.emit(ComposerEvent::ThinkingLevelChanged { model_key, level });
            cx.notify();
        }
    }

    pub(crate) fn selection(&self) -> Option<app::ModelSelection> {
        let index = self.selected_model?;
        self.models.get(index).map(|model| model.selection.clone())
    }

    pub(crate) fn refresh_selection(
        &self,
        saved: &app::ModelSelection,
    ) -> Option<app::ModelSelection> {
        let model = self.models.iter().find(|model| {
            model.selection.provider_id == saved.provider_id
                && model.selection.model_id == saved.model_id
        })?;
        let mut selection = model.selection.clone();
        selection.thinking_level = match saved.thinking_level {
            Some(level) if model.thinking_levels.contains(&level) => Some(level),
            Some(_) => model.selection.thinking_level,
            None => None,
        };
        Some(selection)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_text(cx) || self.command_running {
            return;
        }
        let raw_text = self.text(cx);
        if let Some(invocation) = parse_plugin_command(&raw_text, &self.plugin_commands) {
            self.command_running = true;
            self.pending_command = Some(PendingCommand {
                original_text: raw_text,
                range: invocation.range,
                line: invocation.line,
            });
            self.dismiss_mention();
            cx.emit(ComposerEvent::RunPluginCommand {
                short_name: invocation.short_name,
                name: invocation.name,
                args: invocation.args,
            });
            cx.notify();
            return;
        }
        let text = outgoing_text(&raw_text, &self.pending_mentions);
        let mentions = std::mem::take(&mut self.pending_mentions)
            .into_iter()
            .filter(|mention| !mention.is_default())
            .collect::<Vec<_>>();
        let selection = self.selection();
        self.dismiss_mention();
        self.set_value("", window, cx);
        cx.emit(ComposerEvent::Send {
            text: SharedString::from(text),
            mentions,
            selection,
            default_thinking_level: self.default_thinking_level,
        });
    }

    fn render_pending_mentions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        render_pending_mention_tray(
            "composer",
            &self.pending_mentions,
            cx,
            |composer, key, cx| composer.remove_pending_mention(key, cx),
            Some(Rc::new(|_composer: &mut Composer, id: &str, cx: &mut Context<Composer>| {
                cx.emit(ComposerEvent::PreviewTemplate {
                    id: id.to_owned(),
                });
            })),
        )
    }

    fn selected_model_label(&self) -> SharedString {
        self.selected_model
            .and_then(|index| self.models.get(index))
            .map(|model| model.label.clone())
            .unwrap_or_else(|| SharedString::from(t!("agent.model.default").into_owned()))
    }

    fn selected_reasoning_label(&self) -> Option<SharedString> {
        let active = self.active_model()?;
        if !active
            .thinking_levels
            .iter()
            .any(|level| *level != app::ThinkingLevel::Off)
        {
            return None;
        }
        let current = match self.selected_model {
            Some(index) => self.models.get(index)?.selection.thinking_level,
            None => self.default_thinking_level,
        };
        Some(reasoning_label(current))
    }

    fn render_model_selector(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = cx.entity().downgrade();
        let selected = self.selected_model;
        let model_label = self.selected_model_label();
        let full_label = SharedString::from(
            t!("agent.model.trigger", model = model_label.as_str()).into_owned(),
        );
        let entries = self
            .models
            .iter()
            .enumerate()
            .map(|(index, model)| (index, model.label.clone()))
            .collect::<Vec<_>>();
        let button = SelectTrigger::new("agent-composer-model")
            .variant(SelectTriggerVariant::Ghost)
            .with_size(Size::Small)
            .w_full()
            .min_w_0()
            .icon(Icon::new(concept(Concept::Model)))
            .label(model_label)
            .tooltip(full_label.clone())
            .accessibility_label(full_label)
            .selected(selected.is_some())
            .dropdown_menu(move |menu, _, cx| {
                let default_label = SharedString::from(t!("agent.model.default").into_owned());
                let default_handler = {
                    let composer = composer.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        if let Err(error) =
                            composer.update(cx, |composer, cx| composer.select_default_model(cx))
                        {
                            logging::warn!(
                                reason = %error,
                                "composer closed before the model selection was cleared"
                            );
                        }
                    }
                };
                let menu = menu.item(
                    check_menu_item(default_label, selected.is_none(), None, cx)
                        .on_click(default_handler),
                );
                entries.iter().fold(menu, |menu, (index, entry_label)| {
                    let on_select = {
                        let composer = composer.clone();
                        let index = *index;
                        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            if let Err(error) =
                                composer.update(cx, |composer, cx| composer.select_model(index, cx))
                            {
                                logging::warn!(
                                    reason = %error,
                                    "composer closed before the model selection was applied"
                                );
                            }
                        }
                    };
                    menu.item(
                        check_menu_item(entry_label.clone(), selected == Some(*index), None, cx)
                            .on_click(on_select),
                    )
                })
            });
        div()
            .id("agent-composer-model-slot")
            .flex_1()
            .min_w_0()
            .test_support()
            .child(button)
            .into_any_element()
    }

    fn render_reasoning_selector(
        &self,
        show_label: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let active = self
            .selected_model
            .and_then(|index| self.models.get(index))
            .or_else(|| self.models.first())?;
        let current = match self.selected_model {
            Some(index) => self.models.get(index)?.selection.thinking_level,
            None => self.default_thinking_level,
        };
        let levels = active.thinking_levels.clone();
        if !levels.iter().any(|level| *level != app::ThinkingLevel::Off) {
            return None;
        }
        let off_supported = levels.contains(&app::ThinkingLevel::Off);
        let composer = cx.entity().downgrade();
        let level_label = reasoning_label(current);
        let full_label = SharedString::from(
            t!("agent.reasoning.trigger", level = level_label.as_str()).into_owned(),
        );
        let entries = app::ThinkingLevel::ALL
            .into_iter()
            .filter(|level| *level != app::ThinkingLevel::Off && levels.contains(level))
            .collect::<Vec<_>>();
        let button = SelectTrigger::new("agent-composer-reasoning")
            .variant(SelectTriggerVariant::Ghost)
            .with_size(Size::Small)
            .icon(Icon::new(concept(Concept::Thinking)))
            .when(show_label, |button| button.label(level_label))
            .tooltip(full_label.clone())
            .accessibility_label(full_label)
            .selected(current.is_some())
            .dropdown_menu(move |menu, _, cx| {
                let on_default = {
                    let composer = composer.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        if let Err(error) = composer
                            .update(cx, |composer, cx| composer.select_reasoning_level(None, cx))
                        {
                            logging::warn!(
                                reason = %error,
                                "composer closed before the reasoning level was applied"
                            );
                        }
                    }
                };
                let default_item = check_menu_item(
                    SharedString::from(t!("agent.reasoning.default").into_owned()),
                    current.is_none(),
                    None,
                    cx,
                )
                .on_click(on_default);
                let off_item = if off_supported {
                    let on_off = {
                        let composer = composer.clone();
                        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            if let Err(error) = composer.update(cx, |composer, cx| {
                                composer.select_reasoning_level(Some(app::ThinkingLevel::Off), cx)
                            }) {
                                logging::warn!(
                                    reason = %error,
                                    "composer closed before the reasoning level was applied"
                                );
                            }
                        }
                    };
                    check_menu_item(
                        reasoning_label(Some(app::ThinkingLevel::Off)),
                        current == Some(app::ThinkingLevel::Off),
                        None,
                        cx,
                    )
                    .on_click(on_off)
                } else {
                    check_menu_item(
                        SharedString::from(t!("agent.reasoning.off_unsupported").into_owned()),
                        false,
                        None,
                        cx,
                    )
                    .disabled(true)
                };
                let menu = menu.item(default_item).item(off_item);
                entries.iter().fold(menu, |menu, level| {
                    let on_select = {
                        let composer = composer.clone();
                        let level = Some(*level);
                        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            if let Err(error) = composer.update(cx, |composer, cx| {
                                composer.select_reasoning_level(level, cx)
                            }) {
                                logging::warn!(
                                    reason = %error,
                                    "composer closed before the reasoning level was applied"
                                );
                            }
                        }
                    };
                    menu.item(
                        check_menu_item(
                            reasoning_label(Some(*level)),
                            current == Some(*level),
                            None,
                            cx,
                        )
                        .on_click(on_select),
                    )
                })
            });
        Some(
            div()
                .id("agent-composer-reasoning-slot")
                .flex_shrink_0()
                .test_support()
                .child(button)
                .into_any_element(),
        )
    }

    fn render_permission_selector(
        &self,
        show_label: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let policy = self.approval_policy;
        let composer = cx.entity().downgrade();
        let icon = Icon::new(concept(permission_icon_concept(policy)));
        let color = permission_color(policy, theme);
        let label = permission_label(policy);
        let description = permission_description(policy);
        let accessibility_label = SharedString::from(
            t!("agent.permission.trigger_label", name = label.as_str()).into_owned(),
        );
        let tooltip = SharedString::from(
            t!(
                "agent.permission.tooltip",
                name = label.as_str(),
                description = description.as_str()
            )
            .into_owned(),
        );
        let button = SelectTrigger::new("agent-composer-permission")
            .variant(SelectTriggerVariant::Ghost)
            .with_size(Size::Small)
            .icon(icon)
            .text_color(color)
            .when(show_label, |button| button.label(label))
            .accessibility_label(accessibility_label)
            .tooltip(tooltip)
            .selected(policy != app::AgentApprovalPolicy::AskForApproval)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                [
                    app::AgentApprovalPolicy::AskForApproval,
                    app::AgentApprovalPolicy::ApproveForMe,
                    app::AgentApprovalPolicy::FullAccess,
                ]
                .into_iter()
                .fold(menu.check_side(Side::Right), |menu, item_policy| {
                    menu.item(permission_menu_item(item_policy, policy, composer.clone()))
                })
            });
        div()
            .id("agent-composer-permission-slot")
            .flex_shrink_0()
            .test_support()
            .child(button)
            .into_any_element()
    }

    fn render_context_usage(
        &self,
        show_percent: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let usage = self.context_usage.as_ref()?;
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let percent_value = usage.percent.clamp(0., 100.);
        let summary = context_usage_summary(usage);
        let warning = context_warning(usage);
        let readout_color = if warning {
            theme.colors.status.warning
        } else {
            theme.colors.text.muted
        };
        let progress_accessibility_label = summary.accessibility_label.clone();
        let trigger_accessibility_label = summary.accessibility_label.clone();
        let selected_limit = self.session_context_limit;
        let model_window = self.context_model_window();
        let compact_enabled = !self.running
            && !self.stopping
            && self
                .context_usage
                .as_ref()
                .is_some_and(|usage| usage.tokens > 0);
        let composer = cx.entity().downgrade();
        let tooltip_summary = summary.clone();
        let percent_label = summary.percent.clone();
        let plugin_injected = summary.plugin_injected.clone();
        let button = Button::new("agent-context-usage")
            .ghost()
            .compact()
            .with_size(Size::Small)
            .accessibility_label(trigger_accessibility_label)
            .child(
                ProgressCircle::new("agent-composer-context")
                    .small()
                    .value(percent_value as f32)
                    .color(readout_color)
                    .accessibility_label(progress_accessibility_label),
            )
            .when(show_percent, |button| {
                button.child(
                    typography(
                        div()
                            .id("agent-composer-context-percent")
                            .test_support(),
                        TypographyRole::Metadata,
                        size,
                        cx,
                    )
                    .text_color(readout_color)
                    .child(percent_label),
                )
            })
            .when_some(plugin_injected, |button, injected| {
                button.child(
                    StatusBadge::new(StatusTone::Info, injected)
                        .variant(StatusBadgeVariant::Soft)
                        .id("agent-composer-context-plugin-injected"),
                )
            })
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, cx| {
                let composer = composer.clone();
                let model_max_available = model_max_context_available(model_window);
                let auto_label = if model_window > 0 {
                    let tokens =
                        format::tokens(app::ContextLimit::Auto.effective_window(model_window));
                    SharedString::from(
                        t!("agent.context.auto", tokens = tokens.as_str()).into_owned(),
                    )
                } else {
                    SharedString::from(t!("agent.context.no_window").into_owned())
                };
                let auto_composer = composer.clone();
                let mut app_menu = AppMenu::new()
                    .item(
                        AppMenuItem::new(t!("agent.context.menu_title").into_owned())
                            .disabled(true),
                    )
                    .item(
                        AppMenuItem::new(auto_label)
                            .checked(auto_context_limit_checked(selected_limit, model_window))
                            .on_select(move |_, _, cx| {
                                if let Err(error) = auto_composer.update(cx, |composer, cx| {
                                    composer.select_context_limit(app::ContextLimit::Auto, cx)
                                }) {
                                    logging::warn!(
                                        reason = %error,
                                        "composer closed before the context limit was applied"
                                    );
                                }
                            }),
                    );
                if model_max_available {
                    let tokens = format::tokens(model_window);
                    let label = SharedString::from(
                        t!("agent.context.model_max", tokens = tokens.as_str()).into_owned(),
                    );
                    let model_max_composer = composer.clone();
                    app_menu = app_menu.item(
                        AppMenuItem::new(label)
                            .checked(selected_limit == app::ContextLimit::ModelMax)
                            .on_select(move |_, _, cx| {
                                if let Err(error) = model_max_composer.update(cx, |composer, cx| {
                                    composer.select_context_limit(
                                        app::ContextLimit::ModelMax,
                                        cx,
                                    )
                                }) {
                                    logging::warn!(
                                        reason = %error,
                                        "composer closed before the context limit was applied"
                                    );
                                }
                            }),
                    );
                }
                let presets = context_limit_presets(model_window);
                for preset in &presets {
                    let preset = *preset;
                    let tokens = format::tokens(preset);
                    let label = SharedString::from(
                        t!("agent.context.window_value", tokens = tokens.as_str()).into_owned(),
                    );
                    let preset_composer = composer.clone();
                    app_menu = app_menu.item(
                        AppMenuItem::new(label)
                            .checked(custom_context_limit_value(selected_limit) == Some(preset))
                            .on_select(move |_, _, cx| {
                                if let Err(error) = preset_composer.update(cx, |composer, cx| {
                                    composer.select_context_limit(
                                        app::ContextLimit::Custom(preset),
                                        cx,
                                    )
                                }) {
                                    logging::warn!(
                                        reason = %error,
                                        "composer closed before the context limit was applied"
                                    );
                                }
                            }),
                    );
                }
                let custom_checked = custom_context_limit_value(selected_limit)
                    .is_some_and(|limit| !presets.contains(&limit));
                let custom_enabled =
                    model_window == 0 || model_window >= app::MIN_SESSION_CONTEXT_LIMIT;
                let custom_composer = composer.clone();
                app_menu = app_menu.item(
                    AppMenuItem::new(t!("agent.context.custom").into_owned())
                        .checked(custom_checked)
                        .disabled(!custom_enabled)
                        .on_select(move |_, window, cx| {
                            open_custom_context_limit_dialog(
                                custom_composer.clone(),
                                model_window,
                                window,
                                cx,
                            );
                        }),
                );
                let compact_composer = composer;
                app_menu
                    .separator()
                    .item(
                        AppMenuItem::new(t!("agent.compact").into_owned())
                            .disabled(!compact_enabled)
                            .on_select(move |_, _, cx| {
                                if let Err(error) = compact_composer.update(cx, |composer, cx| {
                                    if composer.running || composer.stopping {
                                        return;
                                    }
                                    cx.emit(ComposerEvent::Compact);
                                }) {
                                    logging::warn!(
                                        reason = %error,
                                        "composer closed before manual compaction"
                                    );
                                }
                            }),
                    )
                    .build_in(menu, window, cx)
            });
        Some(
            div()
                .id("agent-context-usage-slot")
                .flex_shrink_0()
                .tooltip(move |window, cx| {
                    let summary = tooltip_summary.clone();
                    Tooltip::element(move |_, cx| context_usage_tooltip(summary.clone(), cx))
                        .build(window, cx)
                })
                .child(button)
                .test_support()
                .into_any_element(),
        )
    }

    fn render_assistant_accessories(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.assistant_accessories.is_empty() {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let row_gap = theme.style.space.field_detail_gap;
        let mut row = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_start()
            .gap(row_gap);
        for accessory in &self.assistant_accessories {
            let token = format!(
                "{}-{}",
                accessory.plugin.as_str(),
                accessory.descriptor.surface_id()
            );
            let container_id = ElementId::Name(format!("agent-composer-surface-{token}").into());
            let body: AnyElement = if let Some(error) = accessory.error.clone() {
                let on_retry = accessory.on_retry.clone();
                let retry_id =
                    ElementId::Name(format!("agent-composer-surface-retry-{token}").into());
                let retry = action_button(retry_id, true, cx)
                    .small()
                    .label(t!("shell.action.retry").into_owned())
                    .on_click(move |_, window, cx| (on_retry)(window, cx));
                InlineAlert::new(
                    ElementId::Name(format!("agent-composer-surface-error-{token}").into()),
                    error,
                )
                .tone(StatusTone::Danger)
                .title(t!("agent.plugin.surface_unavailable").into_owned())
                .action(retry)
                .into_any_element()
            } else if let Some(view) = accessory.view.as_ref() {
                let mut column = v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap);
                if let Some(error) = view.error() {
                    column = column.child(
                        InlineAlert::new(
                            ElementId::Name(
                                format!("agent-composer-surface-plugin-error-{token}").into(),
                            ),
                            SharedString::from(error.to_owned()),
                        )
                        .tone(StatusTone::Danger),
                    );
                }
                if let Some(tree) = view.tree() {
                    let enabled = !accessory.loading && !view.busy();
                    let sink = accessory.on_event.clone();
                    let resolver = |key: &str| resolve_surface_label(key);
                    column = column.child(plugin_ui::render_ui_tree(
                        &accessory.plugin,
                        tree,
                        view.revision(),
                        &accessory.inputs,
                        enabled,
                        window,
                        cx,
                        &resolver,
                        sink,
                    ));
                    if accessory.loading {
                        column = column.child(surface_loading_row(cx));
                    }
                } else if accessory.loading || view.busy() {
                    column = column.child(surface_loading_row(cx));
                } else if view.error().is_none() {
                    column = column.child(surface_empty_caption(cx));
                }
                column.into_any_element()
            } else if accessory.loading {
                surface_loading_row(cx)
            } else {
                surface_empty_caption(cx)
            };
            row = row.child(
                div()
                    .id(container_id)
                    .flex_1()
                    .min_w_0()
                    .child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .padding(theme.style.space.control_gap)
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap(theme.style.space.control_gap)
                                    .child(body),
                            ),
                    ),
            );
        }
        Some(row.into_any_element())
    }

    fn render_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        if self.plugin_processing {
            let cancel = IconButton::new(
                "agent-composer-cancel-plugin",
                Icon::new(concept(Concept::Close)),
                t!("shell.action.cancel"),
            )
            .with_size(Size::Small)
            .variant(IconButtonVariant::Outline)
            .tooltip(t!("shell.action.cancel"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::CancelPluginProcessing);
            }));
            let state = ActionState::Running { progress: None };
            let processing = MultiStateButton::new("agent-composer-send", state)
                .with_size(Size::Small)
                .label(state, t!("agent.composer.plugin_processing").into_owned())
                .variant(ButtonVariant::Primary)
                .disabled(true);
            return h_flex()
                .items_center()
                .gap(theme.style.space.field_detail_gap)
                .child(div().flex_shrink_0().child(cancel))
                .child(processing)
                .into_any_element();
        }
        let running = self.running;
        let stopping = self.stopping;
        let has_text = self.has_text(cx);
        let style = send_button_style(running, has_text);
        let label = if running || stopping {
            t!("agent.composer.queue")
        } else {
            t!("agent.composer.send")
        };
        let button = MultiStateButton::new("agent-composer-send", ActionState::Idle)
            .with_size(Size::Small)
            .label(ActionState::Idle, label)
            .disabled(!has_text)
            .on_click(cx.listener(|composer, _, window, cx| {
                composer.submit(window, cx);
            }));
        let button = match style {
            SendButtonStyle::Outline => button.variant(ButtonVariant::Default),
            SendButtonStyle::Primary => button.variant(ButtonVariant::Primary),
        };
        let stop = (running || stopping).then(|| {
            action_button("agent-composer-stop", !stopping, cx)
                .outline()
                .small()
                .icon(Icon::new(concept(Concept::Stop)))
                .label(if stopping {
                    t!("agent.composer.stopping").into_owned()
                } else {
                    t!("agent.composer.stop").into_owned()
                })
                .flex_shrink_0()
                .on_click(cx.listener(|composer, _, _, cx| {
                    if !composer.stopping {
                        cx.emit(ComposerEvent::Stop);
                    }
                }))
        });
        h_flex()
            .items_center()
            .gap(theme.style.space.field_detail_gap)
            .children(stop)
            .child(button)
            .into_any_element()
    }

    fn render_toolbar(
        &self,
        window: &mut Window,
        theme: &AppTheme,
        layout: ComposerToolbarLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_labels = match layout {
            ComposerToolbarLayout::Compact => false,
            ComposerToolbarLayout::SingleRow => true,
            ComposerToolbarLayout::Labeled => match self.selected_reasoning_label() {
                Some(reasoning_label) if !self.models.is_empty() => {
                    labeled_toolbar_shows_reasoning_label(
                        &self.selected_model_label(),
                        &reasoning_label,
                        theme,
                        self.toolbar_width,
                        window,
                        cx,
                    )
                }
                _ => true,
            },
        };
        let show_usage_percent =
            composer_usage_percent_visible(self.toolbar_width, text_scale(cx));
        let accessories = self.render_assistant_accessories(window, cx);
        let gap = theme.style.space.field_detail_gap;
        let model_selector = (!self.models.is_empty()).then(|| self.render_model_selector(cx));
        let reasoning_selector = self.render_reasoning_selector(show_labels, cx);
        let permission_selector =
            self.render_permission_selector(layout == ComposerToolbarLayout::SingleRow, cx);
        let context_usage = (layout != ComposerToolbarLayout::Compact || !self.plugin_processing)
            .then(|| self.render_context_usage(show_usage_percent, cx))
            .flatten();
        let action = div()
            .id("agent-composer-action-slot")
            .flex_shrink_0()
            .ml_auto()
            .test_support()
            .child(self.render_action(cx))
            .into_any_element();
        let probe = {
            let composer = cx.weak_entity();
            let measured = self.toolbar_width;
            container_query(move |size, window, cx| {
                if measured != Some(size.width) {
                    let width = size.width;
                    let composer = composer.clone();
                    window.defer(cx, move |_, cx| {
                        if let Some(composer) = composer.upgrade() {
                            composer.update(cx, |composer, cx| {
                                if composer.toolbar_width != Some(width) {
                                    composer.toolbar_width = Some(width);
                                    cx.notify();
                                }
                            });
                        }
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
        };
        let content = match layout {
            ComposerToolbarLayout::SingleRow => h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(gap)
                .when_some(model_selector, |row, model| row.child(model))
                .when_some(reasoning_selector, |row, reasoning| row.child(reasoning))
                .child(permission_selector)
                .when_some(context_usage, |row, usage| row.child(usage))
                .child(action)
                .into_any_element(),
            ComposerToolbarLayout::Compact | ComposerToolbarLayout::Labeled => v_flex()
                .w_full()
                .min_w_0()
                .gap(gap)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(gap)
                        .when_some(model_selector, |row, model| row.child(model))
                        .when_some(reasoning_selector, |row, reasoning| row.child(reasoning))
                        .child(permission_selector),
                )
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(gap)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .when_some(context_usage, |slot, usage| slot.child(usage)),
                        )
                        .child(action),
                )
                .into_any_element(),
        };
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .child(probe)
            .when_some(accessories, |column, row| column.child(row))
            .child(content)
            .into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let scale = text_scale(cx);
        let line_height = text_metrics.line_height * scale;
        let minimum_height = metrics.input_height;
        let vertical_padding = ((minimum_height - line_height) / 2.).max(Pixels::ZERO);
        let content_chrome = vertical_padding * 2.;
        let max_height = line_height * COMPOSER_MAX_ROWS as f32 + content_chrome;
        let height = self.input_height.map(|measured| {
            motion::transition(
                ElementId::from(("agent-composer-height", cx.entity_id())),
                measured.min(max_height),
                if window.is_window_active() {
                    MotionDuration::Emphasis
                } else {
                    MotionDuration::Instant
                },
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            )
        });
        let viewport_height = height.map(|height| (height - content_chrome).max(Pixels::ZERO));
        let composer = cx.weak_entity();
        let drill_composer = cx.weak_entity();
        let back_composer = cx.weak_entity();
        let picker = self.mention.is_active().then(|| {
            MentionPicker::new("agent-composer-mention", &self.mention)
                .on_pick(move |index, window, cx| {
                    if let Some(composer) = composer.upgrade() {
                        composer.update(cx, |composer, cx| {
                            composer.accept_selected_mention(Some(index), window, cx);
                        });
                    }
                })
                .on_drill(move |index, window, cx| {
                    if let Some(composer) = drill_composer.upgrade() {
                        composer.update(cx, |composer, cx| {
                            composer.drill_mention(Some(index), window, cx);
                        });
                    }
                })
                .on_back(move |window, cx| {
                    if let Some(composer) = back_composer.upgrade() {
                        composer.update(cx, |composer, cx| composer.step_back_mention(window, cx));
                    }
                })
        });
        let pending_mentions = self.render_pending_mentions(cx);
        let measured = self.input_height;
        let overflowing = self
            .input_height
            .is_some_and(|measured| measured > max_height);
        let scrollbar_gutter = Scrollbar::width();
        let scroll = self.input_scroll.clone();
        let measure_composer = cx.weak_entity();
        let input_body = div()
            .id("agent-composer-input")
            .test_support()
            .relative()
            .w_full()
            .min_w_0()
            .min_h(minimum_height)
            .when_some(height, |body, height| body.h(height))
            .py(vertical_padding)
            .when_some(self.input.clone(), |body, input| {
                body.child(
                    div()
                        .relative()
                        .w_full()
                        .min_h_0()
                        .child(
                            div()
                                .id("agent-composer-scroll")
                                .w_full()
                                .when_some(viewport_height, |scroll, height| scroll.h(height))
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .on_scroll({
                                    let scroll = scroll.clone();
                                    move |event, window, cx| {
                                        contain_vertical_scroll(&scroll, event, window, cx)
                                    }
                                })
                                .child(
                                    div()
                                        .w_full()
                                        .flex_shrink_0()
                                        .pr(scrollbar_gutter)
                                        .text_size(text_metrics.size * scale)
                                        .line_height(line_height)
                                        .on_children_prepainted(move |children, window, cx| {
                                            let Some(content_height) =
                                                children.first().map(|child| child.size.height)
                                            else {
                                                return;
                                            };
                                            let height = content_height + content_chrome;
                                            if measured == Some(height)
                                                || content_height <= Pixels::ZERO
                                            {
                                                return;
                                            }
                                            let composer = measure_composer.clone();
                                            window.defer(cx, move |_, cx| {
                                                if let Some(composer) = composer.upgrade() {
                                                    composer.update(cx, |composer, cx| {
                                                        composer.input_height = Some(height);
                                                        cx.notify();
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
                                    .id("agent-composer-scrollbar")
                                    .mode(ScrollbarMode::Always),
                            )
                        }),
                )
            });
        let focus_placeholder =
            cx.listener(|composer: &mut Composer, _, window, cx| composer.focus(window, cx));
        let placeholder = empty.then(|| {
            h_flex()
                .id("agent-composer-placeholder")
                .test_support()
                .absolute()
                .top(vertical_padding)
                .left_0()
                .right(scrollbar_gutter)
                .h(line_height)
                .items_center()
                .overflow_hidden()
                .on_click(focus_placeholder)
                .child(
                    typography(div().min_w_0().truncate(), TypographyRole::Control, size, cx)
                        .text_color(colors.text.muted)
                        .child(t!("agent.composer.placeholder").into_owned()),
                )
                .into_any_element()
        });
        let input_body = input_body
            .when_some(placeholder, |body, placeholder| body.child(placeholder))
            .into_any_element();
        let toolbar_layout = composer_toolbar_layout(self.toolbar_width, cx);
        let toolbar = self.render_toolbar(window, &theme, toolbar_layout, cx);
        let frame = ComposerFrame::new("agent-composer-frame")
            .focused(focused)
            .when_some(pending_mentions, |frame, tray| frame.tray(tray))
            .child(input_body)
            .toolbar(toolbar);
        v_flex()
            .id("agent-composer")
            .w_full()
            .gap(theme.style.space.control_gap)
            .p(theme.style.space.panel_padding)
            .bg(colors.surface.panel)
            .border_t(theme.style.border.width)
            .border_color(colors.border.subtle)
            .capture_key_down(cx.listener(|composer, event: &KeyDownEvent, window, cx| {
                if composer.handle_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop::<SemanticLibraryDrag>(cx.listener(
                |composer, drag: &SemanticLibraryDrag, window, cx| {
                    composer.drop_reference(drag.address(), window, cx);
                },
            ))
            .child(frame)
            .when_some(picker, |column, picker| column.child(picker))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ContextUsageSummary {
    percent: SharedString,
    used_title: SharedString,
    used_value: SharedString,
    max_title: SharedString,
    max_value: SharedString,
    compact_title: SharedString,
    compact_value: SharedString,
    remaining_title: SharedString,
    remaining_value: SharedString,
    plugin_injected_title: SharedString,
    plugin_injected: Option<SharedString>,
    accessibility_label: SharedString,
}

fn context_usage_summary(usage: &app::ContextUsage) -> ContextUsageSummary {
    let percent_value = if usage.context_window > 0 {
        (usage.tokens as f64 / usage.context_window as f64 * 100.0).clamp(0.0, 100.0)
    } else {
        usage.percent.clamp(0.0, 100.0)
    };
    let percent = format::percentage(percent_value.round() as u32);
    let used = format::tokens(usage.tokens);
    let effective_window = usage
        .session_context_limit
        .effective_window(usage.model_context_window);
    let window = format::tokens(effective_window);
    let model_window = format::tokens(usage.model_context_window);
    let remaining = format::tokens(usage.context_window.saturating_sub(usage.tokens));
    let compact_at = format::tokens(usage.compact_at);
    let plugin_injected = (usage.plugin_injected > 0).then(|| {
        let injected = format::tokens(usage.plugin_injected);
        SharedString::from(
            t!(
                "agent.composer.context_plugin_injected",
                tokens = injected.as_str()
            )
            .into_owned(),
        )
    });
    let max_value = if effective_window < usage.model_context_window {
        t!(
            "agent.context.limit_override_value",
            limit = window.as_str(),
            model = model_window.as_str()
        )
        .into_owned()
    } else {
        t!("agent.context.window_value", tokens = window.as_str()).into_owned()
    };
    ContextUsageSummary {
        percent: SharedString::from(percent.clone()),
        used_title: SharedString::from(t!("agent.context.used").into_owned()),
        used_value: SharedString::from(
            t!(
                "agent.context.used_value",
                tokens = used.as_str(),
                percent = percent.as_str()
            )
            .into_owned(),
        ),
        max_title: SharedString::from(t!("agent.context.max_context").into_owned()),
        max_value: SharedString::from(max_value),
        compact_title: SharedString::from(t!("agent.context.auto_compact").into_owned()),
        compact_value: SharedString::from(
            t!("agent.context.window_value", tokens = compact_at.as_str()).into_owned(),
        ),
        remaining_title: SharedString::from(t!("agent.context.remaining").into_owned()),
        remaining_value: SharedString::from(
            t!("agent.context.remaining_value", tokens = remaining.as_str()).into_owned(),
        ),
        plugin_injected_title: SharedString::from(t!("agent.context.plugin_injected").into_owned()),
        plugin_injected,
        accessibility_label: SharedString::from(
            t!(
                "agent.context.label",
                percent = percent.as_str(),
                used = used.as_str(),
                limit = window.as_str()
            )
            .into_owned(),
        ),
    }
}

fn context_tooltip_row(
    label: SharedString,
    value: SharedString,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let label_color = theme.colors.text.muted;
    let value_color = theme.colors.text.primary;
    let gap = theme.style.space.control_gap * 2.;
    h_flex()
        .justify_between()
        .items_center()
        .gap(gap)
        .child(
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(label_color)
                .child(label),
        )
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(value_color)
                .child(value),
        )
}

fn context_usage_tooltip(summary: ContextUsageSummary, cx: &App) -> impl IntoElement + use<> {
    let injected_row = summary.plugin_injected.as_ref().map(|injected| {
        context_tooltip_row(
            summary.plugin_injected_title.clone(),
            injected.clone(),
            cx,
        )
    });
    v_flex()
        .gap_1()
        .child(context_tooltip_row(
            summary.used_title,
            summary.used_value,
            cx,
        ))
        .child(context_tooltip_row(summary.max_title, summary.max_value, cx))
        .child(context_tooltip_row(
            summary.compact_title,
            summary.compact_value,
            cx,
        ))
        .child(context_tooltip_row(
            summary.remaining_title,
            summary.remaining_value,
            cx,
        ))
        .when_some(injected_row, |column, row| column.child(row))
}

fn open_custom_context_limit_dialog(
    composer: WeakEntity<Composer>,
    model_window: u64,
    window: &mut Window,
    cx: &mut App,
) {
    let placeholder = SharedString::from(t!("agent.context.custom_placeholder").into_owned());
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let input_for_dialog = input.clone();
    let title = SharedString::from(t!("agent.context.custom_title").into_owned());
    let min_label = format::tokens(app::MIN_SESSION_CONTEXT_LIMIT);
    let max_label = format::tokens(model_window);
    let description = if model_window > 0 {
        SharedString::from(
            t!(
                "agent.context.custom_description",
                min = min_label.as_str(),
                max = max_label.as_str()
            )
            .into_owned(),
        )
    } else {
        SharedString::from(
            t!(
                "agent.context.custom_description_min",
                min = min_label.as_str()
            )
            .into_owned(),
        )
    };
    let invalid_message = if model_window > 0 {
        SharedString::from(
            t!(
                "agent.context.custom_invalid",
                min = min_label.as_str(),
                max = max_label.as_str()
            )
            .into_owned(),
        )
    } else {
        SharedString::from(
            t!(
                "agent.context.custom_invalid_min",
                min = min_label.as_str()
            )
            .into_owned(),
        )
    };
    let validation_error: Rc<RefCell<Option<SharedString>>> = Rc::new(RefCell::new(None));
    let validation_error_for_dialog = validation_error.clone();
    window.open_app_dialog(cx, move |_, cx| {
        let raw = input_for_dialog.read(cx).value().to_string();
        let valid = parse_context_limit_input(&raw)
            .is_some_and(|limit| context_limit_in_range(limit, model_window));
        let error = validation_error_for_dialog
            .borrow()
            .clone()
            .filter(|_| !valid);
        let show_error = error.is_some();
        let actions = DialogActions::new()
            .cancel(t!("shell.action.cancel"))
            .primary(t!("agent.context.custom_save"));
        let composer = composer.clone();
        let input = input_for_dialog.clone();
        let title = title.clone();
        let description = description.clone();
        let validation_error = validation_error_for_dialog.clone();
        let invalid_message = invalid_message.clone();
        AppDialog::new("agent-context-limit-custom")
            .variant(DialogVariant::Form)
            .size(DialogSize::Small)
            .title(title)
            .actions(actions)
            .child(
                Field::new(t!("agent.context.max_context").into_owned())
                    .description(description)
                    .error(error)
                    .child(
                        InputField::new(&input)
                            .invalid(show_error)
                            .aria_label(t!("agent.context.max_context").into_owned()),
                    ),
            )
            .on_confirm(move |_, _, cx| {
                let raw = input.read(cx).value().to_string();
                let Some(limit) = parse_context_limit_input(&raw)
                    .filter(|limit| context_limit_in_range(*limit, model_window))
                else {
                    *validation_error.borrow_mut() = Some(invalid_message.clone());
                    cx.refresh_windows();
                    return false;
                };
                if let Err(error) = composer.update(cx, |composer, cx| {
                    composer.select_context_limit(app::ContextLimit::Custom(limit), cx)
                }) {
                    logging::warn!(
                        reason = %error,
                        "composer closed before custom context limit was applied"
                    );
                }
                true
            })
    });
}

fn permission_icon_concept(policy: app::AgentApprovalPolicy) -> Concept {
    match policy {
        app::AgentApprovalPolicy::AskForApproval => Concept::PermissionAsk,
        app::AgentApprovalPolicy::ApproveForMe => Concept::PermissionAuto,
        app::AgentApprovalPolicy::FullAccess => Concept::PermissionFull,
    }
}

fn permission_label(policy: app::AgentApprovalPolicy) -> SharedString {
    SharedString::from(match policy {
        app::AgentApprovalPolicy::AskForApproval => t!("agent.permission.ask").into_owned(),
        app::AgentApprovalPolicy::ApproveForMe => {
            t!("agent.permission.approve_for_me").into_owned()
        }
        app::AgentApprovalPolicy::FullAccess => t!("agent.permission.full_access").into_owned(),
    })
}

fn permission_description(policy: app::AgentApprovalPolicy) -> SharedString {
    SharedString::from(match policy {
        app::AgentApprovalPolicy::AskForApproval => {
            t!("agent.permission.ask_description").into_owned()
        }
        app::AgentApprovalPolicy::ApproveForMe => {
            t!("agent.permission.approve_for_me_description").into_owned()
        }
        app::AgentApprovalPolicy::FullAccess => {
            t!("agent.permission.full_access_description").into_owned()
        }
    })
}

fn permission_color(policy: app::AgentApprovalPolicy, theme: &AppTheme) -> Hsla {
    match policy {
        app::AgentApprovalPolicy::AskForApproval => theme.colors.text.muted,
        app::AgentApprovalPolicy::ApproveForMe => theme.colors.text.secondary,
        app::AgentApprovalPolicy::FullAccess => theme.colors.status.warning,
    }
}

fn permission_menu_item(
    policy: app::AgentApprovalPolicy,
    current: app::AgentApprovalPolicy,
    composer: WeakEntity<Composer>,
) -> PopupMenuItem {
    let label = permission_label(policy);
    let accessibility_label = label.clone();
    let checked = policy == current;
    PopupMenuItem::element(move |_, cx| {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let color = permission_color(policy, theme);
        h_flex()
            .flex_1()
            .min_h(theme.style.size_metrics(size).list_row_height)
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                Icon::new(concept(permission_icon_concept(policy)))
                    .with_size(Size::Small)
                    .text_color(color),
            )
            .child(
                typography(div(), TypographyRole::Control, size, cx)
                    .text_color(color)
                    .child(label.clone()),
            )
    })
    .accessibility_label(accessibility_label)
    .checked(checked)
    .on_click(move |_, _, cx| {
        if let Err(error) = composer.update(cx, |composer, cx| {
            composer.select_approval_policy(policy, cx)
        }) {
            logging::warn!(
                reason = %error,
                "composer closed before the permission policy was applied"
            );
        }
    })
}

fn reasoning_label(level: Option<app::ThinkingLevel>) -> SharedString {
    SharedString::from(
        match level {
            None => t!("agent.reasoning.default"),
            Some(app::ThinkingLevel::Off) => t!("agent.reasoning.off"),
            Some(app::ThinkingLevel::Minimal) => t!("agent.reasoning.minimal"),
            Some(app::ThinkingLevel::Low) => t!("agent.reasoning.low"),
            Some(app::ThinkingLevel::Medium) => t!("agent.reasoning.medium"),
            Some(app::ThinkingLevel::High) => t!("agent.reasoning.high"),
            Some(app::ThinkingLevel::Xhigh) => t!("agent.reasoning.xhigh"),
            Some(app::ThinkingLevel::Max) => t!("agent.reasoning.max"),
            Some(_) => t!("agent.reasoning.other"),
        }
        .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::base::Scrollbar;
    use gpui_kit::component::{Root, Size};
    use gpui_kit::test::{TestInput, TestWindowExt as _};
    use gpui_kit::{
        AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, IntoElement,
        ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, Styled as _, Subscription,
        TestAppContext, VisualTestContext, Window, div, point, px,
    };

    use rust_i18n::t;
    use theme::{AppTheme, StyleTheme, ThemePreference, ThemeRegistry, TypographyRole};

    use crate::design::{
        MentionCandidate, MentionCandidateKind, MentionState, mention_refinement_marker,
    };
    use crate::state::preferences::{AGENT_DEFAULT_MODEL_KEY, agent_model_key};

    use super::{
        AtTrigger, AtTriggerKind, COMPOSER_MAX_ROWS, Composer, ComposerEvent, ComposerModel,
        EnterAction, MentionContext, PendingCommand, PendingMention, PluginCommand,
        PluginCommandEffect, RemoteMentionRequest, SendButtonStyle, MentionSurface,
        apply_plugin_command_text, auto_context_limit_checked, composer_usage_percent_visible,
        context_limit_in_range, context_limit_presets, context_usage_summary, context_warning,
        custom_context_limit_value, enter_action, ghost_select_trigger_width, has_real_input,
        matches_plugin_command, matches_skill, model_max_context_available, outgoing_text,
        parse_at_trigger, parse_context_limit_input, parse_plugin_command, parse_slash_trigger,
        permission_color, permission_icon_concept, plugin_command_effect, push_pending_mention,
        refinement_acceptance, send_button_style, unified_candidates,
    };

    fn usage(tokens: u64, context_window: u64, compact_at: u64, percent: f64) -> app::ContextUsage {
        app::ContextUsage {
            tokens,
            base_estimated: tokens,
            plugin_injected: 0,
            context_window,
            model_context_window: context_window,
            session_context_limit: app::ContextLimit::Auto,
            input_budget: context_window * 85 / 100,
            compact_at,
            percent,
        }
    }

    #[test]
    fn composer_usage_percent_needs_room_and_scales_with_text() {
        assert!(!composer_usage_percent_visible(None, 1.));
        assert!(composer_usage_percent_visible(Some(px(278.)), 1.));
        assert!(!composer_usage_percent_visible(Some(px(258.)), 1.));
        assert!(!composer_usage_percent_visible(Some(px(278.)), 1.25));
        assert!(composer_usage_percent_visible(Some(px(358.)), 1.25));
    }

    #[test]
    fn context_usage_warns_at_compact_threshold_or_eighty_percent() {
        assert!(!context_warning(&usage(79_999, 100_000, 80_000, 79.9)));
        assert!(context_warning(&usage(80_000, 100_000, 80_000, 80.)));
        assert!(context_warning(&usage(10_000, 100_000, 10_000, 10.)));
        assert!(context_warning(&usage(81_000, 100_000, 95_000, 81.)));
    }

    #[test]
    fn context_usage_summary_reports_consistent_max_used_remaining_and_compact() {
        let mut usage = usage(124_000, 400_000, 352_000, 31.);
        usage.model_context_window = 1_000_000;
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let summary = context_usage_summary(&usage);
        assert_eq!(summary.max_title.as_ref(), "Max context");
        assert_eq!(summary.max_value.as_ref(), "400k / 1M tokens");
        assert_eq!(summary.compact_title.as_ref(), "Auto-compact at");
        assert_eq!(summary.compact_value.as_ref(), "352k tokens");
        assert_eq!(summary.used_title.as_ref(), "Used");
        assert_eq!(summary.used_value.as_ref(), "124k tokens (31%)");
        assert_eq!(summary.remaining_title.as_ref(), "Remaining");
        assert_eq!(summary.remaining_value.as_ref(), "276k tokens");
        assert_eq!(
            summary.accessibility_label.as_ref(),
            "Context 31% of 124k/400k tokens"
        );
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let summary = context_usage_summary(&usage);
        assert_eq!(summary.max_title.as_ref(), "最大上下文");
        assert_eq!(summary.compact_title.as_ref(), "自动压缩阈值");
        assert_eq!(summary.used_title.as_ref(), "已使用");
        assert_eq!(summary.remaining_title.as_ref(), "剩余");
        assert_eq!(summary.max_value.as_ref(), "400k / 1M tokens");
        assert_eq!(summary.used_value.as_ref(), "124k tokens（31%）");
        assert_eq!(summary.remaining_value.as_ref(), "276k tokens");
        assert_eq!(summary.compact_value.as_ref(), "352k tokens");
    }

    #[test]
    fn context_usage_summary_shows_plugin_injected_tokens_separately() {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let mut usage = usage(10_000, 100_000, 80_000, 10.);
        usage.base_estimated = 8_000;
        usage.plugin_injected = 2_000;
        let summary = context_usage_summary(&usage);
        assert_eq!(summary.used_value.as_ref(), "10k tokens (10%)");
        assert_eq!(
            summary.plugin_injected.as_ref().map(|value| value.as_ref()),
            Some("+2k plugin")
        );
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let summary = context_usage_summary(&usage);
        assert_eq!(
            summary.plugin_injected.as_ref().map(|value| value.as_ref()),
            Some("+2k 插件注入")
        );
    }

    #[test]
    fn context_usage_summary_shows_session_override_against_the_model_window() {
        let mut usage = usage(13_000, 64_000, 43_200, 20.3);
        usage.model_context_window = 1_000_000;
        usage.session_context_limit = app::ContextLimit::Custom(64_000);
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let summary = context_usage_summary(&usage);
        assert_eq!(summary.max_value.as_ref(), "64k / 1M tokens");
        assert_eq!(summary.used_value.as_ref(), "13k tokens (20%)");
        assert_eq!(summary.remaining_value.as_ref(), "51k tokens");
    }

    #[test]
    fn context_usage_summary_reports_the_effective_window_for_each_limit_mode() {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let mut usage = usage(10_000, 400_000, 352_000, 2.5);
        usage.model_context_window = 1_000_000;
        assert_eq!(
            context_usage_summary(&usage).max_value.as_ref(),
            "400k / 1M tokens"
        );
        usage.session_context_limit = app::ContextLimit::ModelMax;
        usage.context_window = 1_000_000;
        assert_eq!(
            context_usage_summary(&usage).max_value.as_ref(),
            "1M tokens"
        );
        usage.session_context_limit = app::ContextLimit::Custom(64_000);
        usage.context_window = 64_000;
        assert_eq!(
            context_usage_summary(&usage).max_value.as_ref(),
            "64k / 1M tokens"
        );
    }

    #[test]
    fn context_limit_menu_checks_follow_the_model_window() {
        assert!(model_max_context_available(1_000_000));
        assert!(!model_max_context_available(app::AUTO_CONTEXT_LIMIT));
        assert!(!model_max_context_available(200_000));
        assert!(auto_context_limit_checked(
            app::ContextLimit::Auto,
            1_000_000
        ));
        assert!(auto_context_limit_checked(
            app::ContextLimit::ModelMax,
            200_000
        ));
        assert!(!auto_context_limit_checked(
            app::ContextLimit::ModelMax,
            1_000_000
        ));
        assert!(!auto_context_limit_checked(
            app::ContextLimit::Custom(64_000),
            1_000_000
        ));
        assert_eq!(
            custom_context_limit_value(app::ContextLimit::Custom(64_000)),
            Some(64_000)
        );
        assert_eq!(
            custom_context_limit_value(app::ContextLimit::ModelMax),
            None
        );
        assert_eq!(custom_context_limit_value(app::ContextLimit::Auto), None);
    }

    #[test]
    fn context_limit_presets_filter_below_the_model_window_and_parse_custom_values() {
        assert_eq!(
            context_limit_presets(128_000),
            vec![32_000, 64_000]
        );
        assert_eq!(context_limit_presets(0), vec![32_000, 64_000, 128_000, 200_000, 500_000]);
        assert_eq!(parse_context_limit_input("48k"), Some(48_000));
        assert_eq!(parse_context_limit_input("64,000"), Some(64_000));
        assert_eq!(parse_context_limit_input("1m"), Some(1_000_000));
        assert_eq!(parse_context_limit_input(" 32 K "), Some(32_000));
        assert_eq!(parse_context_limit_input("abc"), None);
        assert_eq!(parse_context_limit_input(""), None);
        assert!(context_limit_in_range(8_000, 128_000));
        assert!(!context_limit_in_range(7_999, 128_000));
        assert!(context_limit_in_range(128_000, 128_000));
        assert!(!context_limit_in_range(128_001, 128_000));
        assert!(context_limit_in_range(1_000_000, 0));
    }

    struct ContextGaugeHost {
        composer: Entity<Composer>,
        _subscription: Subscription,
    }

    impl Render for ContextGaugeHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.composer.clone()
        }
    }

    #[gpui_kit::test]
    fn context_gauge_menu_selects_session_limit_and_runs_compact(cx: &mut TestAppContext) {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let changes = Rc::new(RefCell::new(Vec::new()));
        let compacts = Rc::new(RefCell::new(0usize));
        let composer_slot: Rc<RefCell<Option<Entity<Composer>>>> =
            Rc::new(RefCell::new(None));
        let changes_for_host = changes.clone();
        let compacts_for_host = compacts.clone();
        let slot = composer_slot.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            *slot.borrow_mut() = Some(composer.clone());
            let subscription = cx.subscribe(&composer, {
                let changes = changes_for_host.clone();
                let compacts = compacts_for_host.clone();
                move |_: &mut Root, _, event: &ComposerEvent, _| match event {
                    ComposerEvent::ContextLimitChanged(limit) => changes.borrow_mut().push(*limit),
                    ComposerEvent::Compact => *compacts.borrow_mut() += 1,
                    _ => {}
                }
            });
            Root::new(
                cx.new(|_| ContextGaugeHost {
                    composer,
                    _subscription: subscription,
                }),
                window,
                cx,
            )
        });
        let composer = composer_slot
            .borrow()
            .clone()
            .expect("composer created");
        composer.update_in(window, |composer, _window, cx| {
            let selection = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "test-model",
                1_000_000,
                4_096,
            )
            .with_connection_revision("test-revision");
            composer.set_models(
                vec![ComposerModel::new(
                    "Test Model",
                    selection,
                    vec![app::ThinkingLevel::Off],
                )],
                None,
                &BTreeMap::new(),
                cx,
            );
            composer.set_context_usage(
                Some(app::ContextUsage {
                    tokens: 124_000,
                    base_estimated: 124_000,
                    plugin_injected: 0,
                    context_window: 400_000,
                    model_context_window: 1_000_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 368_000,
                    compact_at: 352_000,
                    percent: 31.,
                }),
                cx,
            );
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("agent-context-usage", cx);
        });
        window.run_until_parked();
        let preset_center = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .find_by_label("64k tokens")
                .bounds()
                .center()
        });
        window.simulate_click(preset_center, Default::default());
        window.run_until_parked();
        assert_eq!(
            *changes.borrow(),
            vec![app::ContextLimit::Custom(64_000)]
        );
        let updated = composer
            .read_with(window, |composer, _| composer.context_usage.clone())
            .expect("context usage");
        assert_eq!(updated.context_window, 64_000);
        assert_eq!(updated.model_context_window, 1_000_000);
        assert_eq!(
            updated.session_context_limit,
            app::ContextLimit::Custom(64_000)
        );
        assert_eq!(updated.tokens, 124_000);
        assert_eq!(updated.percent, 100.);

        composer.update_in(window, |composer, _window, cx| composer.set_running(true, cx));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("agent-context-usage", cx);
        });
        window.run_until_parked();
        let disabled_compact_center = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .find_by_label("Compact context")
                .bounds()
                .center()
        });
        window.simulate_click(disabled_compact_center, Default::default());
        window.run_until_parked();
        assert_eq!(*compacts.borrow(), 0);
        window.simulate_keystrokes("escape");
        window.run_until_parked();

        composer.update_in(window, |composer, _window, cx| composer.set_running(false, cx));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("agent-context-usage", cx);
        });
        window.run_until_parked();
        let compact_center = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .find_by_label("Compact context")
                .bounds()
                .center()
        });
        window.simulate_click(compact_center, Default::default());
        window.run_until_parked();
        assert_eq!(*compacts.borrow(), 1);
    }

    #[gpui_kit::test]
    fn context_limit_menu_offers_model_maximum_only_above_the_auto_limit(cx: &mut TestAppContext) {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let changes = Rc::new(RefCell::new(Vec::new()));
        let composer_slot: Rc<RefCell<Option<Entity<Composer>>>> = Rc::new(RefCell::new(None));
        let changes_for_host = changes.clone();
        let slot = composer_slot.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            *slot.borrow_mut() = Some(composer.clone());
            let subscription = cx.subscribe(&composer, {
                let changes = changes_for_host.clone();
                move |_: &mut Root, _, event: &ComposerEvent, _| {
                    if let ComposerEvent::ContextLimitChanged(limit) = event {
                        changes.borrow_mut().push(*limit);
                    }
                }
            });
            Root::new(
                cx.new(|_| ContextGaugeHost {
                    composer,
                    _subscription: subscription,
                }),
                window,
                cx,
            )
        });
        let composer = composer_slot
            .borrow()
            .clone()
            .expect("composer created");
        composer.update_in(window, |composer, _window, cx| {
            let large = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "large",
                1_000_000,
                128_000,
            )
            .with_connection_revision("test-revision");
            let small = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "small",
                200_000,
                64_000,
            )
            .with_connection_revision("test-revision");
            composer.set_models(
                vec![
                    ComposerModel::new("Large", large, Vec::new()),
                    ComposerModel::new("Small", small, Vec::new()),
                ],
                None,
                &BTreeMap::new(),
                cx,
            );
            composer.set_context_usage(
                Some(app::ContextUsage {
                    tokens: 10_000,
                    base_estimated: 10_000,
                    plugin_injected: 0,
                    context_window: 400_000,
                    model_context_window: 1_000_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 368_000,
                    compact_at: 352_000,
                    percent: 2.5,
                }),
                cx,
            );
        });
        settle(window);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("agent-context-usage", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("Auto (400k tokens)").is_some());
            assert!(
                menu.try_find_by_label("Model maximum (1M tokens)")
                    .is_some()
            );
        });
        let model_max_center = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .find_by_label("Model maximum (1M tokens)")
                .bounds()
                .center()
        });
        window.simulate_click(model_max_center, Default::default());
        window.run_until_parked();
        assert_eq!(*changes.borrow(), vec![app::ContextLimit::ModelMax]);
        let updated = composer
            .read_with(window, |composer, _| composer.context_usage.clone())
            .expect("context usage");
        assert_eq!(updated.context_window, 1_000_000);
        assert_eq!(updated.session_context_limit, app::ContextLimit::ModelMax);

        composer.update_in(window, |composer, _window, cx| composer.select_model(1, cx));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("agent-context-usage", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("Auto (200k tokens)").is_some());
            assert!(
                menu.try_find_by_label("Model maximum (200k tokens)")
                    .is_none()
            );
        });
        let auto_center = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .find_by_label("Auto (200k tokens)")
                .bounds()
                .center()
        });
        window.simulate_click(auto_center, Default::default());
        window.run_until_parked();
        assert_eq!(
            *changes.borrow(),
            vec![app::ContextLimit::ModelMax, app::ContextLimit::Auto]
        );
        let updated = composer
            .read_with(window, |composer, _| composer.context_usage.clone())
            .expect("context usage");
        assert_eq!(updated.context_window, 200_000);
        assert_eq!(updated.session_context_limit, app::ContextLimit::Auto);
    }

    #[gpui_kit::test]
    fn switching_models_recalculates_context_usage_with_the_session_limit(
        cx: &mut TestAppContext,
    ) {
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(720.));
        composer.update_in(window, |composer, _window, cx| {
            let large = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "large",
                1_000_000,
                4_096,
            )
            .with_connection_revision("test-revision");
            let small = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "small",
                32_000,
                4_096,
            )
            .with_connection_revision("test-revision");
            composer.set_models(
                vec![
                    ComposerModel::new("Large", large, Vec::new()),
                    ComposerModel::new("Small", small, Vec::new()),
                ],
                None,
                &BTreeMap::new(),
                cx,
            );
            composer.set_context_usage(Some(usage(16_000, 400_000, 352_000, 4.)), cx);
            composer.select_context_limit(app::ContextLimit::Custom(64_000), cx);
            let limited = composer.context_usage.clone().expect("context usage");
            assert_eq!(limited.context_window, 64_000);
            assert_eq!(
                limited.session_context_limit,
                app::ContextLimit::Custom(64_000)
            );
            composer.select_model(1, cx);
            let switched = composer.context_usage.clone().expect("context usage");
            assert_eq!(switched.context_window, 32_000);
            assert_eq!(switched.model_context_window, 32_000);
            assert_eq!(
                switched.session_context_limit,
                app::ContextLimit::Custom(64_000)
            );
            assert_eq!(switched.tokens, 16_000);
            assert!((switched.percent - 50.0).abs() < 1e-9);
        });
    }

    #[test]
    fn permission_policies_map_to_lucide_concepts() {
        assert_eq!(
            permission_icon_concept(app::AgentApprovalPolicy::AskForApproval),
            crate::design::icons::Concept::PermissionAsk
        );
        assert_eq!(
            permission_icon_concept(app::AgentApprovalPolicy::ApproveForMe),
            crate::design::icons::Concept::PermissionAuto
        );
        assert_eq!(
            permission_icon_concept(app::AgentApprovalPolicy::FullAccess),
            crate::design::icons::Concept::PermissionFull
        );
    }

    #[gpui_kit::test]
    fn permission_selector_renders_and_switches_with_warning_color(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(720.));
        settle(window);
        let trigger = bounds_of(window, "agent-composer-permission");
        assert!(trigger.size.width > Pixels::ZERO);
        assert!(trigger.size.height > Pixels::ZERO);
        window.update(|_, cx| {
            let theme = cx.global::<AppTheme>();
            assert_eq!(
                permission_color(app::AgentApprovalPolicy::AskForApproval, theme),
                theme.colors.text.muted
            );
            assert_eq!(
                permission_color(app::AgentApprovalPolicy::ApproveForMe, theme),
                theme.colors.text.secondary
            );
            assert_eq!(
                permission_color(app::AgentApprovalPolicy::FullAccess, theme),
                theme.colors.status.warning
            );
        });
        composer.update_in(window, |composer, _, cx| {
            composer.select_approval_policy(app::AgentApprovalPolicy::FullAccess, cx);
        });
        settle(window);
        assert_eq!(
            composer.read_with(window, |composer, _| composer.approval_policy()),
            app::AgentApprovalPolicy::FullAccess
        );
        assert!(window.update(|window, _| window.try_find("agent-composer-permission").is_some()));
    }

    #[gpui_kit::test]
    fn selecting_permission_policy_emits_the_policy_change(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let changes = Rc::new(RefCell::new(Vec::new()));
        let (host, window) = cx.add_window_view({
            let changes = changes.clone();
            move |window, cx| {
                let composer = cx.new(|cx| Composer::new(window, cx));
                let subscription = cx.subscribe(&composer, {
                    let changes = changes.clone();
                    move |_: &mut Host, _, event: &ComposerEvent, _| {
                        if let ComposerEvent::ApprovalPolicyChanged(policy) = event {
                            changes.borrow_mut().push(*policy);
                        }
                    }
                });
                Host {
                    composer,
                    sent: Rc::new(RefCell::new(Vec::new())),
                    _subscription: subscription,
                }
            }
        });
        let composer = host.read_with(window, |host, _| host.composer.clone());
        composer.update_in(window, |composer, _, cx| {
            composer.select_approval_policy(app::AgentApprovalPolicy::ApproveForMe, cx);
        });
        assert_eq!(
            changes.borrow().as_slice(),
            &[app::AgentApprovalPolicy::ApproveForMe]
        );
    }

    #[test]
    fn enter_sends_and_shift_enter_inserts_a_newline() {
        assert_eq!(enter_action(false, false, false), EnterAction::Send);
        assert_eq!(enter_action(true, false, false), EnterAction::InsertNewline);
    }

    #[test]
    fn enter_does_nothing_while_composing_or_when_empty() {
        assert_eq!(enter_action(false, true, false), EnterAction::Ignore);
        assert_eq!(enter_action(false, false, true), EnterAction::Ignore);
    }

    #[test]
    fn default_context_mentions_do_not_enable_send() {
        let defaults = vec![default_mention("@{linxiao}", "林霄")];
        assert!(!has_real_input("", &defaults));
        assert!(!has_real_input("   ", &defaults));
        assert_eq!(
            send_button_style(false, has_real_input("", &defaults)),
            SendButtonStyle::Outline
        );
        assert_eq!(send_button_style(false, false), SendButtonStyle::Outline);
    }

    #[test]
    fn text_or_a_real_mention_switches_send_to_primary() {
        assert!(has_real_input("hello", &[]));
        assert!(has_real_input(
            "",
            &[pending_template("template:character/profile")]
        ));
        assert_eq!(
            send_button_style(false, has_real_input("hello", &[])),
            SendButtonStyle::Primary
        );
        assert_eq!(
            send_button_style(
                false,
                has_real_input("", &[pending_template("template:character/profile")])
            ),
            SendButtonStyle::Primary
        );
    }

    #[test]
    fn running_send_stays_a_send_action() {
        assert_eq!(send_button_style(true, false), SendButtonStyle::Outline);
        assert_eq!(send_button_style(true, true), SendButtonStyle::Primary);
    }

    #[test]
    fn default_context_mentions_keep_the_raw_reference_payload() {
        let defaults = vec![default_mention("@{linxiao}", "林霄")];
        assert_eq!(outgoing_text("draft", &defaults), "@{linxiao} draft");
        assert_eq!(outgoing_text("", &defaults), "@{linxiao}");
        assert_eq!(outgoing_text("draft", &[]), "draft");
        assert_eq!(outgoing_text("\\#shot a\\_b", &[]), "#shot a_b");
        assert_eq!(outgoing_text("a\\_b", &defaults), "@{linxiao} a_b");
    }

    #[gpui_kit::test]
    fn pasting_markdown_inserts_text_into_the_composer(cx: &mut TestAppContext) {
        let (composer, window) = test_composer(cx);
        composer.update_in(window, |composer, window, cx| {
            composer.set_value("start", window, cx);
            composer.focus(window, cx);
        });
        draw(window);
        window.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("# 标题\n\n第一段".to_string()));
        });
        let paste = if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-v"
        };
        window.simulate_keystrokes(paste);
        window.run_until_parked();
        let text = composer.read_with(window, |composer, cx| composer.text(cx));
        assert!(text.contains("# 标题\n\n第一段"), "{text}");
    }

    #[test]
    fn composer_placeholder_cues_references_and_skills_in_both_languages() {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let placeholder = t!("agent.composer.placeholder").into_owned();
        assert!(placeholder.contains('@'));
        assert!(placeholder.contains('/'));
        assert!(!placeholder.contains('\n'));
        assert!(!placeholder.to_lowercase().contains("continue"));
        drop(english);
        let chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let placeholder = t!("agent.composer.placeholder").into_owned();
        assert!(placeholder.contains('@'));
        assert!(placeholder.contains('/'));
        assert!(!placeholder.contains('\n'));
        assert!(!placeholder.contains("继续"));
        drop(chinese);
    }

    #[gpui_kit::test]
    fn seeded_default_mention_keeps_the_placeholder_visible(cx: &mut TestAppContext) {
        let (composer, window) = test_composer(cx);
        composer.update_in(window, |composer, _window, cx| {
            composer.seed_default_mention("@{linxiao}", "林霄", cx);
            assert!(composer.text(cx).is_empty());
            assert!(!composer.has_text(cx));
            assert_eq!(composer.pending_mentions().len(), 1);
            assert!(composer.pending_mentions()[0].is_default());
        });
        draw(window);
        assert!(
            window.update(|window, _| window.try_find("agent-composer-placeholder").is_some()),
            "the placeholder remains mounted while only defaults are pending"
        );
        composer.update_in(window, |composer, window, cx| {
            composer.set_value("hello", window, cx);
            assert!(composer.has_text(cx));
        });
    }

    #[gpui_kit::test]
    fn composing_marked_text_removes_the_placeholder_until_cancel(cx: &mut TestAppContext) {
        let (composer, window) = test_composer(cx);
        settle(window);
        assert!(
            window.update(|window, _| window.try_find("agent-composer-placeholder").is_some()),
            "the empty composer shows its placeholder"
        );
        window.update(|window, cx| {
            let editor = composer.read(cx).input().expect("composer input").clone();
            let bounds = window.find("rich-text-editor").bounds();
            let mut input = TestInput::new(ElementInputHandler::new(bounds, editor), window);
            input.compose_text(None, "n", Some(1..1), cx);
        });
        settle(window);
        assert!(
            window.update(|window, _| window.try_find("agent-composer-placeholder").is_none()),
            "marked text hides the placeholder"
        );
        window.update(|window, cx| {
            let editor = composer.read(cx).input().expect("composer input").clone();
            let bounds = window.find("rich-text-editor").bounds();
            let mut input = TestInput::new(ElementInputHandler::new(bounds, editor), window);
            input.compose_text(None, "", None, cx);
        });
        settle(window);
        assert!(
            window.update(|window, _| window.try_find("agent-composer-placeholder").is_some()),
            "cancelling the composition brings the placeholder back"
        );
    }

    struct Host {
        composer: Entity<Composer>,
        sent: Rc<RefCell<Vec<String>>>,
        _subscription: Subscription,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.composer.clone()
        }
    }

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn test_composer(
        cx: &mut TestAppContext,
    ) -> (Entity<Composer>, &mut gpui_kit::VisualTestContext) {
        install_test_theme(cx);
        let (host, window) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            let subscription = cx.subscribe(&composer, |_: &mut Host, _, _: &ComposerEvent, _| {});
            Host {
                composer,
                sent: Rc::new(RefCell::new(Vec::new())),
                _subscription: subscription,
            }
        });
        let composer = host.read_with(window, |host, _| host.composer.clone());
        (composer, window)
    }

    #[gpui_kit::test]
    fn sending_clears_the_input(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let sent = Rc::new(RefCell::new(Vec::new()));
        let (host, cx) = cx.add_window_view({
            let sent = sent.clone();
            move |window, cx| {
                let composer = cx.new(|cx| Composer::new(window, cx));
                let subscription = cx.subscribe(&composer, {
                    let sent = sent.clone();
                    move |_: &mut Host, _, event: &ComposerEvent, _| {
                        if let ComposerEvent::Send { text, .. } = event {
                            sent.borrow_mut().push(text.to_string());
                        }
                    }
                });
                Host {
                    composer,
                    sent: sent.clone(),
                    _subscription: subscription,
                }
            }
        });
        let composer = host.read_with(cx, |host, _| host.composer.clone());
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("hello", window, cx);
            composer.submit(window, cx);
            assert!(composer.value(cx).to_string().is_empty());
        });
        assert_eq!(
            host.read_with(cx, |host, _| host.sent.borrow().as_slice().to_vec()),
            vec!["hello".to_string()]
        );
    }

    fn pending_template(key: &str) -> PendingMention {
        PendingMention {
            key: key.to_owned(),
            label: key.to_owned(),
            reference: Some(app::MentionCandidateRef::Template {
                id: key.trim_start_matches("template:").to_owned(),
                kind: app::TemplateKind::Drafting,
                scope: app::TemplateScope::Builtin,
            }),
            template_kind: Some(app::TemplateKind::Drafting),
            default_source: None,
            restored: None,
        }
    }

    fn default_mention(source: &str, label: &str) -> PendingMention {
        PendingMention {
            key: source.to_owned(),
            label: label.to_owned(),
            reference: None,
            template_kind: None,
            default_source: Some(source.to_owned()),
            restored: None,
        }
    }

    #[test]
    fn pending_mentions_deduplicate_by_key() {
        let mut pending = Vec::new();
        push_pending_mention(&mut pending, pending_template("template:character/profile"));
        push_pending_mention(&mut pending, pending_template("template:character/profile"));
        assert_eq!(pending.len(), 1);
    }

    #[gpui_kit::test]
    fn selecting_a_template_attaches_one_chip_and_removes_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (host, cx) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            let subscription = cx.subscribe(&composer, |_: &mut Host, _, _: &ComposerEvent, _| {});
            Host {
                composer,
                sent: Rc::new(RefCell::new(Vec::new())),
                _subscription: subscription,
            }
        });
        let composer = host.read_with(cx, |host, _| host.composer.clone());
        composer.update_in(cx, |composer, window, cx| {
            let candidate = MentionCandidate::template_fixture(
                "character/profile",
                app::TemplateKind::Drafting,
                app::TemplateScope::Builtin,
            );
            composer.mention.refresh(vec![candidate.clone()], 0..0);
            composer.accept_selected_mention(None, window, cx);
            assert_eq!(composer.pending_mentions().len(), 1);
            assert_eq!(
                composer.pending_mentions()[0].template_kind,
                Some(app::TemplateKind::Drafting)
            );
            composer.mention.refresh(vec![candidate], 0..0);
            composer.accept_selected_mention(None, window, cx);
            assert_eq!(composer.pending_mentions().len(), 1);
            composer.remove_pending_mention("template:character/profile", cx);
            assert!(composer.pending_mentions().is_empty());
        });
    }

    #[gpui_kit::test]
    fn template_chip_tray_removes_by_key(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (host, cx) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            let subscription = cx.subscribe(&composer, |_: &mut Host, _, _: &ComposerEvent, _| {});
            Host {
                composer,
                sent: Rc::new(RefCell::new(Vec::new())),
                _subscription: subscription,
            }
        });
        let composer = host.read_with(cx, |host, _| host.composer.clone());
        composer.update_in(cx, |composer, _window, cx| {
            push_pending_mention(
                &mut composer.pending_mentions,
                pending_template("template:character/profile"),
            );
            assert!(composer.render_pending_mentions(cx).is_some());
            composer.remove_pending_mention("template:character/profile", cx);
            assert!(composer.pending_mentions.is_empty());
            assert!(composer.render_pending_mentions(cx).is_none());
            composer.active_scope = Some(app::MentionScope::Templates);
            composer.mention.refresh(
                vec![MentionCandidate::template_fixture(
                    "character/profile",
                    app::TemplateKind::Drafting,
                    app::TemplateScope::Builtin,
                )],
                0..0,
            );
            composer.dismiss_mention();
            assert!(composer.active_scope.is_none());
            assert!(!composer.mention.is_active());
        });
    }

    #[test]
    fn parse_at_trigger_routes_scopes_and_ignores_emails_and_live_refs() {
        let bare = parse_at_trigger("@", 1).expect("bare trigger");
        assert_eq!(bare.kind, AtTriggerKind::Unified);
        assert_eq!(bare.query, "");
        assert_eq!(bare.range, 0..1);

        let tpl = parse_at_trigger("write @template:char", 20).expect("template trigger");
        assert_eq!(tpl.kind, AtTriggerKind::Templates);
        assert_eq!(tpl.query, "char");
        assert_eq!(tpl.range, 6..20);

        let canvas = parse_at_trigger("@canvas:main", 12).expect("canvas trigger");
        assert_eq!(canvas.kind, AtTriggerKind::Canvas);
        assert_eq!(canvas.query, "main");

        let asset = parse_at_trigger("@asset:hero", 11).expect("asset trigger");
        assert_eq!(asset.kind, AtTriggerKind::Assets);
        assert_eq!(asset.query, "hero");

        assert!(parse_at_trigger("user@example.com", 16).is_none());
        assert!(parse_at_trigger("@{entity/hero}", 14).is_none());
    }

    #[test]
    fn parse_slash_trigger_requires_message_start_and_rejects_spaces_and_paths() {
        let bare = parse_slash_trigger("/", 1).expect("bare slash trigger");
        assert_eq!(bare.query, "");
        assert_eq!(bare.range, 0..1);

        let indented = parse_slash_trigger("  /work", 7).expect("indented slash trigger");
        assert_eq!(indented.query, "work");
        assert_eq!(indented.range, 2..7);

        let scoped = parse_slash_trigger("/skill:work", 11).expect("skill prefix trigger");
        assert_eq!(scoped.query, "work");
        assert_eq!(scoped.range, 0..11);

        assert!(parse_slash_trigger("/skill:work ", 12).is_none());
        assert!(parse_slash_trigger("check a/b", 9).is_none());
        assert!(parse_slash_trigger("16/9", 4).is_none());
        assert!(parse_slash_trigger("https://a.b", 11).is_none());
        assert!(parse_slash_trigger("@entity/default", 15).is_none());
    }

    fn skill_entry(
        name: &str,
        display_name: &str,
        description: &str,
        location: &str,
    ) -> app::SkillEntry {
        app::SkillEntry {
            name: name.to_owned(),
            display_name: display_name.to_owned(),
            description: description.to_owned(),
            location: location.to_owned(),
            disable_model_invocation: false,
            source: app::ResourceSource::Builtin,
        }
    }

    #[test]
    fn matches_skill_filters_protocol_skills_and_searches_names_and_descriptions() {
        let skills = vec![
            skill_entry(
                "protocol/entity",
                "Entity XML protocol",
                "Internal entity schema",
                "builtin://protocol/entity/SKILL.md",
            ),
            skill_entry(
                "workflow",
                "Workflow fallback",
                "Fallback description",
                "builtin://workflow/SKILL.md",
            ),
            skill_entry(
                "custom-story",
                "Custom story helper",
                "Draft scenes with continuity checks",
                "project://.agents/skills/custom-story/SKILL.md",
            ),
        ];

        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let all = matches_skill(&skills, "");
        assert_eq!(all.len(), 2);
        let workflow = all
            .iter()
            .find(|candidate| candidate.address() == "skill:workflow")
            .expect("builtin skill");
        assert_eq!(workflow.label(), "Video production workflow");
        assert_eq!(workflow.insert_text(), "/skill:workflow ");
        assert!(matches!(
            workflow.kind(),
            MentionCandidateKind::Skill {
                name,
                builtin: true
            } if name == "workflow"
        ));

        let by_id = matches_skill(&skills, "custom-story");
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].address(), "skill:custom-story");
        assert_eq!(by_id[0].insert_text(), "/skill:custom-story ");

        let by_localized_name = matches_skill(&skills, "Video production workflow");
        assert_eq!(by_localized_name.len(), 1);
        assert_eq!(by_localized_name[0].address(), "skill:workflow");

        let by_raw_display_name = matches_skill(&skills, "Custom story helper");
        assert_eq!(by_raw_display_name.len(), 1);
        assert_eq!(by_raw_display_name[0].address(), "skill:custom-story");

        let by_raw_builtin_name = matches_skill(&skills, "Workflow fallback");
        assert_eq!(by_raw_builtin_name.len(), 1);
        assert_eq!(by_raw_builtin_name[0].address(), "skill:workflow");

        let by_description = matches_skill(&skills, "continuity checks");
        assert_eq!(by_description.len(), 1);
        assert_eq!(by_description[0].address(), "skill:custom-story");

        assert!(matches_skill(&skills, "Entity XML protocol").is_empty());
        drop(_english);
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let by_localized_chinese_name = matches_skill(&skills, "视频制作工作流");
        assert_eq!(by_localized_chinese_name.len(), 1);
        assert_eq!(by_localized_chinese_name[0].address(), "skill:workflow");
    }

    #[test]
    fn skill_candidates_do_not_consume_slash_refinement() {
        let candidate = MentionCandidate::from_skill(&skill_entry(
            "workflow",
            "Workflow fallback",
            "Fallback description",
            "builtin://workflow/SKILL.md",
        ));
        let mut state = MentionState::default();
        state.refresh(vec![candidate], 0..1);
        assert!(refinement_acceptance(&state, "/", false).is_none());
        assert!(refinement_acceptance(&state, "#", false).is_none());
    }

    #[test]
    fn unified_empty_query_keeps_all_three_scope_entries() {
        let symbols: Vec<MentionCandidate> = (0..5)
            .map(|idx| {
                MentionCandidate::symbol_fixture(
                    &format!("Hero {idx}"),
                    &format!("entity/hero-{idx}"),
                )
            })
            .collect();
        let templates: Vec<MentionCandidate> = (0..5)
            .map(|idx| {
                MentionCandidate::template_fixture(
                    &format!("character/profile-{idx}"),
                    app::TemplateKind::Drafting,
                    app::TemplateScope::Builtin,
                )
            })
            .collect();

        let candidates = unified_candidates(MentionSurface::Composer, &symbols, &templates, true);
        assert_eq!(candidates.len(), 13);
        let categories: Vec<&str> = candidates
            .iter()
            .filter_map(|candidate| match candidate.kind() {
                MentionCandidateKind::Category { scope } => Some(*scope),
                _ => None,
            })
            .collect();
        assert_eq!(categories, vec!["template", "canvas", "asset"]);
    }

    #[test]
    fn unified_prompt_help_surface_omits_global_asset_scope() {
        let symbols = vec![MentionCandidate::symbol_fixture("Hero", "entity/hero")];
        let templates: Vec<MentionCandidate> = (0..3)
            .map(|idx| {
                MentionCandidate::template_fixture(
                    &format!("prompt/portrait-{idx}"),
                    app::TemplateKind::Fragment,
                    app::TemplateScope::Project,
                )
            })
            .collect();
        let candidates =
            unified_candidates(MentionSurface::PromptHelp, &symbols, &templates, true);
        assert_eq!(candidates.len(), 5);
        let categories: Vec<&str> = candidates
            .iter()
            .filter_map(|candidate| match candidate.kind() {
                MentionCandidateKind::Category { scope } => Some(*scope),
                _ => None,
            })
            .collect();
        assert_eq!(categories, vec!["template"]);
        assert!(candidates.iter().any(|candidate| matches!(
            candidate.kind(),
            MentionCandidateKind::Template {
                scope: app::TemplateScope::Project,
                ..
            }
        )));
    }

    #[test]
    fn unified_filtered_query_keeps_symbols_and_all_matching_templates() {
        let symbols = vec![MentionCandidate::symbol_fixture("Hero", "entity/hero")];
        let templates: Vec<MentionCandidate> = (0..8)
            .map(|idx| {
                MentionCandidate::template_fixture(
                    &format!("character/profile-{idx}"),
                    app::TemplateKind::Drafting,
                    app::TemplateScope::Builtin,
                )
            })
            .collect();

        let candidates = unified_candidates(MentionSurface::Composer, &symbols, &templates, false);
        assert_eq!(candidates.len(), 9);
        assert!(matches!(
            candidates[0].kind(),
            MentionCandidateKind::Symbol(_)
        ));
        assert!(
            candidates[1..]
                .iter()
                .all(|candidate| matches!(candidate.kind(), MentionCandidateKind::Template { .. }))
        );
    }

    #[test]
    fn template_candidates_do_not_consume_slash_or_hash_refinement() {
        assert_eq!(mention_refinement_marker("/", false), Some('/'));
        assert_eq!(mention_refinement_marker("#", false), Some('#'));
        assert_eq!(mention_refinement_marker("a", false), None);

        let mut state = MentionState::default();
        state.refresh(
            vec![MentionCandidate::template_fixture(
                "character/profile",
                app::TemplateKind::Drafting,
                app::TemplateScope::Builtin,
            )],
            0..1,
        );
        assert!(refinement_acceptance(&state, "/", false).is_none());
        assert!(refinement_acceptance(&state, "#", false).is_none());
    }

    #[gpui_kit::test]
    fn a_changed_query_invalidates_a_slow_remote_result(cx: &mut TestAppContext) {
        let (composer, cx) = test_composer(cx);
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("@a", window, cx);
            let trigger = parse_at_trigger("@a", 2).expect("a trigger");
            composer.mention.refresh(
                vec![MentionCandidate::symbol_fixture("Hero", "entity/hero")],
                trigger.range.clone(),
            );
            composer.mention_context = Some(MentionContext::Trigger(trigger.clone()));
            composer.remote_request = Some(RemoteMentionRequest {
                trigger: trigger.clone(),
                scope: app::MentionScope::ProjectCanvases,
            });
            composer.active_scope = Some(app::MentionScope::ProjectCanvases);
            let request_id = composer.mention_request_id;
            let input = composer.input.clone().expect("editor");
            input.update(cx, |editor, cx| {
                editor
                    .set_source_text("@ab", window, cx)
                    .expect("query typed");
            });
            composer.apply_remote_mentions(request_id, Vec::new(), cx);
            assert!(composer.mention.is_active());
        });
    }

    #[gpui_kit::test]
    fn stale_candidates_do_not_delete_new_text_when_accepted(cx: &mut TestAppContext) {
        let (composer, cx) = test_composer(cx);
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("@ab", window, cx);
            composer.mention.refresh(
                vec![MentionCandidate::symbol_fixture("Hero", "entity/hero")],
                0..2,
            );
            composer.mention_context = Some(MentionContext::Trigger(AtTrigger {
                kind: AtTriggerKind::Unified,
                query: "a".to_owned(),
                range: 0..2,
            }));
            composer.accept_selected_mention(None, window, cx);
            assert_eq!(composer.value(cx).as_ref(), "@ab");
            assert!(composer.pending_mentions().is_empty());
        });
    }

    #[gpui_kit::test]
    fn escape_invalidates_a_pending_remote_request(cx: &mut TestAppContext) {
        let (composer, cx) = test_composer(cx);
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("@a", window, cx);
            let trigger = parse_at_trigger("@a", 2).expect("a trigger");
            composer.request_remote_mentions(&trigger, app::MentionScope::ProjectCanvases, cx);
            let request_id = composer.mention_request_id;
            composer.dismiss_mention();
            composer.apply_remote_mentions(request_id, Vec::new(), cx);
            assert!(!composer.mention.is_active());
            assert!(composer.remote_request.is_none());
        });
    }

    #[gpui_kit::test]
    fn restoring_cleared_drafts_keeps_text_and_mentions(cx: &mut TestAppContext) {
        let (composer, cx) = test_composer(cx);
        composer.update_in(cx, |composer, window, cx| {
            composer.restore_draft(
                "first draft".to_owned(),
                vec![pending_template("template:character/profile")],
                window,
                cx,
            );
            assert_eq!(composer.value(cx).as_ref(), "first draft");
            assert_eq!(composer.pending_mentions().len(), 1);
            composer.restore_draft("second draft".to_owned(), Vec::new(), window, cx);
            assert_eq!(composer.value(cx).as_ref(), "first draft\n\nsecond draft");
            assert_eq!(composer.pending_mentions().len(), 1);

            let sent = "#shot C:\\_new `a\\_b`";
            composer.replace_draft(sent, Vec::new(), window, cx);
            assert_eq!(outgoing_text(&composer.value(cx), &[]), sent);
        });
    }

    struct AssistantWidthHost {
        composer: Entity<Composer>,
        width: Pixels,
    }

    impl Render for AssistantWidthHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            gpui_kit::base::v_flex()
                .size_full()
                .w(self.width)
                .child(div().flex_1())
                .child(self.composer.clone())
        }
    }

    fn assistant_width_composer(
        cx: &mut TestAppContext,
    ) -> (Entity<Composer>, &mut VisualTestContext) {
        install_test_theme(cx);
        composer_at_width(cx, px(360.))
    }

    fn composer_at_width(
        cx: &mut TestAppContext,
        width: Pixels,
    ) -> (Entity<Composer>, &mut VisualTestContext) {
        let (host, window) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            AssistantWidthHost { composer, width }
        });
        let composer = host.read_with(window, |host, _| host.composer.clone());
        (composer, window)
    }

    fn draw(window: &mut VisualTestContext) {
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
    }

    fn settle(window: &mut VisualTestContext) {
        draw(window);
        draw(window);
        window
            .background_executor
            .advance_clock(Duration::from_secs(2));
        draw(window);
        draw(window);
    }

    fn height_of(window: &mut VisualTestContext, id: &'static str) -> Pixels {
        window.update(|window, _| window.find(id).bounds().size.height)
    }

    fn bounds_of(window: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
        window.update(|window, _| window.find(id).bounds())
    }

    fn measured_input_height(
        composer: &Entity<Composer>,
        window: &mut VisualTestContext,
    ) -> Pixels {
        composer.read_with(window, |composer, _| {
            composer.input_height.unwrap_or(Pixels::ZERO)
        })
    }

    struct ComposerLineMetrics {
        border: Pixels,
        frame_padding: Pixels,
        padding_x: Pixels,
        line_height: Pixels,
        input_height: Pixels,
        vertical_padding: Pixels,
    }

    fn composer_line_metrics(window: &mut VisualTestContext) -> ComposerLineMetrics {
        window.update(|_, cx| {
            let style = &cx.global::<AppTheme>().style;
            let metrics = style.size_metrics(Size::Small);
            let text = style.typography(TypographyRole::Control, style.default_size);
            let line_height = text.line_height * crate::design::text_scale(cx);
            ComposerLineMetrics {
                border: style.border.width,
                frame_padding: style.space.field_detail_gap,
                padding_x: style.space.field_detail_gap + style.space.control_padding_x,
                line_height,
                input_height: metrics.input_height,
                vertical_padding: ((metrics.input_height - line_height) / 2.).max(Pixels::ZERO),
            }
        })
    }

    fn composer_bounds(
        window: &mut VisualTestContext,
    ) -> (Bounds<Pixels>, Bounds<Pixels>, Option<Bounds<Pixels>>) {
        window.update(|window, _| {
            (
                window.find("agent-composer-frame").bounds(),
                window.find("rich-text-editor").bounds(),
                window
                    .try_find("agent-composer-placeholder")
                    .map(|placeholder| placeholder.bounds()),
            )
        })
    }

    fn composer_caret_bounds(
        composer: &Entity<Composer>,
        window: &mut VisualTestContext,
    ) -> Option<Bounds<Pixels>> {
        composer.read_with(window, |composer, cx| {
            composer
                .input
                .as_ref()
                .and_then(|input| input.read(cx).caret_window_bounds())
        })
    }

    #[gpui_kit::test]
    fn composer_text_placeholder_and_caret_share_one_content_line(cx: &mut TestAppContext) {
        let (composer, window) = test_composer(cx);
        settle(window);
        let metrics = composer_line_metrics(window);
        let (frame, editor, placeholder) = composer_bounds(window);
        let placeholder = placeholder.expect("the empty composer shows its placeholder");
        let input = bounds_of(window, "agent-composer-input");
        assert_eq!(
            editor.left() - frame.left(),
            metrics.border + metrics.padding_x
        );
        assert_eq!(placeholder.left(), editor.left());
        assert_eq!(placeholder.top(), editor.top());
        assert_eq!(editor.size.height, metrics.line_height);
        assert_eq!(placeholder.size.height, metrics.line_height);
        assert_eq!(input.size.height, metrics.input_height);
        assert_eq!(
            input.top() - frame.top(),
            metrics.border + metrics.frame_padding
        );
        assert_eq!(
            editor.top() - frame.top(),
            metrics.border + metrics.frame_padding + metrics.vertical_padding
        );

        let empty_caret = composer_caret_bounds(&composer, window).expect("empty caret");
        assert_eq!(empty_caret.left(), editor.left());
        assert!(
            empty_caret.size.height < metrics.input_height,
            "the empty caret stays on the text line: {:?}",
            empty_caret.size.height
        );

        composer.update_in(window, |composer, window, cx| {
            composer.set_value("one line", window, cx);
        });
        settle(window);
        let (typed_frame, typed_editor, placeholder) = composer_bounds(window);
        assert!(placeholder.is_none());
        assert_eq!(typed_editor.left(), editor.left());
        assert_eq!(typed_editor.size.height, metrics.line_height);
        assert_eq!(
            height_of(window, "agent-composer-input"),
            metrics.input_height
        );
        assert_eq!(typed_frame.size.height, frame.size.height);
        let typed_caret = composer_caret_bounds(&composer, window).expect("typed caret");
        assert_eq!(typed_caret.left(), empty_caret.left());
        assert!(
            (typed_caret.size.height - empty_caret.size.height).abs() <= px(2.),
            "empty caret {:?} and typed caret {:?} should share one line",
            empty_caret.size.height,
            typed_caret.size.height
        );

        composer.update_in(window, |composer, window, cx| {
            composer.set_value("one\ntwo", window, cx);
        });
        settle(window);
        let (multiline_frame, multiline_editor, placeholder) = composer_bounds(window);
        assert!(placeholder.is_none());
        assert_eq!(multiline_editor.size.height, metrics.line_height * 2.);
        assert_eq!(
            height_of(window, "agent-composer-input"),
            metrics.input_height + metrics.line_height
        );
        assert!(
            multiline_frame.size.height > frame.size.height,
            "wrapped text grows the single composer frame"
        );
    }

    #[gpui_kit::test]
    fn composer_reserves_a_scrollbar_gutter_beside_the_text(cx: &mut TestAppContext) {
        let (composer, window) = assistant_width_composer(cx);
        settle(window);
        let metrics = composer_line_metrics(window);
        let gutter = Scrollbar::width();
        let (empty_frame, empty_editor, placeholder) = composer_bounds(window);
        let placeholder = placeholder.expect("the empty composer shows its placeholder");
        assert_eq!(
            empty_frame.right() - empty_editor.right(),
            metrics.border + metrics.padding_x + gutter,
            "the text wraps before the scrollbar strip"
        );
        assert_eq!(
            empty_frame.right() - placeholder.right(),
            metrics.border + metrics.padding_x + gutter,
            "the placeholder ends where the text does"
        );

        let long_text = "The rain kept falling over the inn while the lanterns swayed across the \
            wet street and the character waited in the doorway. "
            .repeat(3);
        composer.update_in(window, |composer, window, cx| {
            composer.set_value(long_text, window, cx);
        });
        settle(window);
        let (wrapped_frame, wrapped_editor, placeholder) = composer_bounds(window);
        assert!(placeholder.is_none());
        assert_eq!(
            wrapped_editor.size.width, empty_editor.size.width,
            "wrapped text keeps the same content width"
        );
        assert_eq!(
            wrapped_frame.right() - wrapped_editor.right(),
            metrics.border + metrics.padding_x + gutter,
            "the reserved strip stays free while the content scrolls"
        );
    }

    #[gpui_kit::test]
    fn composer_frame_grows_and_shrinks_with_wrapped_text(cx: &mut TestAppContext) {
        let (composer, window) = assistant_width_composer(cx);
        settle(window);
        assert!(
            height_of(window, "rich-text-editor") > Pixels::ZERO,
            "the empty editor keeps a line box"
        );

        composer.update_in(window, |composer, window, cx| {
            composer.set_value("one line", window, cx);
        });
        settle(window);
        let one_line_frame = height_of(window, "agent-composer-frame");
        let one_line_measured = measured_input_height(&composer, window);
        let one_line_editor = height_of(window, "rich-text-editor");
        assert!(
            one_line_editor > Pixels::ZERO,
            "the editor renders its line"
        );
        assert!(
            one_line_measured >= one_line_editor,
            "the frame measures the whole editor: {one_line_measured:?} vs {one_line_editor:?}"
        );

        let long_text = "The rain kept falling over the inn while the lanterns swayed across \
            the wet street and the character waited in the doorway. "
            .repeat(3);
        composer.update_in(window, |composer, window, cx| {
            composer.set_value(long_text.clone(), window, cx);
        });
        settle(window);
        let wrapped_frame = height_of(window, "agent-composer-frame");
        let wrapped_measured = measured_input_height(&composer, window);
        let wrapped_editor = height_of(window, "rich-text-editor");
        assert!(
            wrapped_measured > one_line_measured + px(48.),
            "wrapped text grows the measured height: {wrapped_measured:?} vs {one_line_measured:?}"
        );
        assert!(
            wrapped_frame > one_line_frame + px(48.),
            "wrapped text grows the composer frame: {wrapped_frame:?} vs {one_line_frame:?}"
        );
        assert!(
            wrapped_editor > one_line_editor + px(48.),
            "wrapped text grows the visible editor: {wrapped_editor:?} vs {one_line_editor:?}"
        );

        composer.update_in(window, |composer, window, cx| {
            composer.set_value("one line", window, cx);
        });
        settle(window);
        let shrunk_frame = height_of(window, "agent-composer-frame");
        assert!(
            shrunk_frame < wrapped_frame,
            "deleting back to one line shrinks the composer frame: {shrunk_frame:?} vs \
             {wrapped_frame:?}"
        );
        assert!(
            (shrunk_frame - one_line_frame).abs() <= px(1.),
            "the composer returns to its one-line height: {shrunk_frame:?} vs {one_line_frame:?}"
        );
    }

    fn configure_toolbar_models(composer: &Entity<Composer>, window: &mut VisualTestContext) {
        composer.update_in(window, |composer, _window, cx| {
            let selection = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "qwen3.8-flash-next",
                128_000,
                4_096,
            )
            .with_connection_revision("test-revision");
            composer.set_models(
                vec![ComposerModel::new(
                    "Colab Client · qwen3.8-flash-next",
                    selection,
                    vec![app::ThinkingLevel::Off, app::ThinkingLevel::High],
                )],
                None,
                &BTreeMap::new(),
                cx,
            );
            composer.select_model(0, cx);
            composer.set_context_usage(
                Some(app::ContextUsage {
                    tokens: 0,
                    base_estimated: 0,
                    plugin_injected: 0,
                    context_window: 1_000_000,
                    model_context_window: 1_000_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 850_000,
                    compact_at: 765_000,
                    percent: 0.,
                }),
                cx,
            );
        });
    }

    #[gpui_kit::test]
    fn composer_toolbar_wraps_into_two_control_rows_and_anchors_the_action(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let (narrow_composer, narrow) = composer_at_width(cx, px(320.));
        configure_toolbar_models(&narrow_composer, narrow);
        settle(narrow);
        let narrow_frame = bounds_of(narrow, "agent-composer-frame");
        let narrow_model = bounds_of(narrow, "agent-composer-model-slot");
        let narrow_reasoning = bounds_of(narrow, "agent-composer-reasoning-slot");
        let narrow_permission = bounds_of(narrow, "agent-composer-permission-slot");
        let narrow_readout = bounds_of(narrow, "agent-context-usage");
        let narrow_action = bounds_of(narrow, "agent-composer-action-slot");
        let (border, frame_padding) = narrow.update(|_, cx| {
            let style = &cx.global::<AppTheme>().style;
            (style.border.width, style.space.field_detail_gap)
        });
        assert!(
            narrow_reasoning.bottom() <= narrow_action.top(),
            "narrow controls wrap into two deliberate rows: {narrow_reasoning:?} vs {narrow_action:?}"
        );
        assert_eq!(narrow_model.top(), narrow_reasoning.top());
        assert_eq!(narrow_model.top(), narrow_permission.top());
        assert!(
            narrow_reasoning.left() >= narrow_model.right()
                && narrow_permission.left() >= narrow_reasoning.right(),
            "the choice row keeps model, reasoning and permission in order"
        );
        assert!(
            (narrow_frame.right() - border - frame_padding - narrow_action.right()).abs() <= px(1.),
            "the action slot stays anchored at the trailing edge: {narrow_action:?} inside {narrow_frame:?}"
        );
        assert!(
            narrow_readout.left() >= narrow_frame.left() + border
                && narrow_action.left() >= narrow_readout.right(),
            "the bottom row keeps usage and action in order"
        );
        assert!(
            narrow_action.left() >= narrow_frame.left() + border
                && narrow_action.right() <= narrow_frame.right() - border
                && narrow_action.size.width > Pixels::ZERO,
            "the action slot is never truncated"
        );

        let (labeled_composer, labeled) = composer_at_width(cx, px(400.));
        configure_toolbar_models(&labeled_composer, labeled);
        settle(labeled);
        let labeled_model = bounds_of(labeled, "agent-composer-model-slot");
        let labeled_reasoning = bounds_of(labeled, "agent-composer-reasoning-slot");
        let labeled_permission = bounds_of(labeled, "agent-composer-permission-slot");
        assert!(
            labeled_reasoning.size.width <= narrow_reasoning.size.width + px(1.),
            "the reasoning text falls back to its icon control when the model label cannot share the row"
        );
        assert!(
            labeled_model.size.width > narrow_model.size.width,
            "the collapsed reasoning label leaves the model selector more room"
        );
        assert_eq!(
            labeled_permission.size.width, narrow_permission.size.width,
            "permission stays visible as an icon choice on narrow panels"
        );

        let (wide_composer, wide) = composer_at_width(cx, px(720.));
        configure_toolbar_models(&wide_composer, wide);
        settle(wide);
        let wide_frame = bounds_of(wide, "agent-composer-frame");
        let wide_model = bounds_of(wide, "agent-composer-model-slot");
        let wide_reasoning = bounds_of(wide, "agent-composer-reasoning-slot");
        let wide_permission = bounds_of(wide, "agent-composer-permission-slot");
        let wide_action = bounds_of(wide, "agent-composer-action-slot");
        assert!(
            (wide_model.center().y - wide_reasoning.center().y).abs() <= px(1.)
                && (wide_model.center().y - wide_permission.center().y).abs() <= px(1.),
            "wide toolbars keep every control on one row"
        );
        assert!(
            wide_permission.size.width > narrow_permission.size.width,
            "wide single-row layout shows the permission name"
        );
        assert!(
            (wide_frame.right() - border - frame_padding - wide_action.right()).abs() <= px(1.),
            "the wide action slot stays anchored at the trailing edge"
        );
    }

    #[gpui_kit::test]
    fn tactile_400_panel_prioritizes_the_default_model_label_and_drops_reasoning_text(
        cx: &mut TestAppContext,
    ) {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut preference = ThemePreference::default();
            preference.style = StyleTheme::Tactile;
            theme::install(
                ThemeRegistry::with_builtins().resolve(&preference, None),
                cx,
            );
        });
        let (composer, window) = composer_at_width(cx, px(392.));
        configure_toolbar_models(&composer, window);
        composer.update_in(window, |composer, _, cx| composer.select_default_model(cx));
        settle(window);
        let model = bounds_of(window, "agent-composer-model-slot");
        let reasoning = bounds_of(window, "agent-composer-reasoning-slot");
        let permission = bounds_of(window, "agent-composer-permission-slot");
        let full_model_width = window.update(|window, cx| {
            let theme = cx.global::<AppTheme>();
            ghost_select_trigger_width(
                Some(t!("agent.model.default").as_ref()),
                theme,
                window,
                cx,
            )
        });
        assert!(
            reasoning.size.width <= permission.size.width + px(1.),
            "Tactile 400 collapses the secondary reasoning text to the compact icon control: {reasoning:?} vs {permission:?}"
        );
        assert!(
            model.size.width >= full_model_width,
            "the model selector can show its full default label: {model:?} needs {full_model_width:?}"
        );
        drop(english);
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let (composer, window) = composer_at_width(cx, px(392.));
        configure_toolbar_models(&composer, window);
        composer.update_in(window, |composer, _, cx| composer.select_default_model(cx));
        settle(window);
        let reasoning = bounds_of(window, "agent-composer-reasoning-slot");
        let permission = bounds_of(window, "agent-composer-permission-slot");
        assert!(
            reasoning.size.width > permission.size.width + px(10.),
            "zh-CN labels fit at Tactile 400 so the reasoning text stays visible: {reasoning:?} vs {permission:?}"
        );
    }

    #[gpui_kit::test]
    fn composer_compact_usage_shows_percentage_beside_the_ring_when_room_permits(
        cx: &mut TestAppContext,
    ) {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(320.));
        configure_toolbar_models(&composer, window);
        composer.update_in(window, |composer, _window, cx| {
            composer.set_context_usage(
                Some(app::ContextUsage {
                    tokens: 18_240,
                    base_estimated: 18_240,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 9.12,
                }),
                cx,
            );
        });
        settle(window);
        let idle_frame = bounds_of(window, "agent-composer-frame");
        let idle_model = bounds_of(window, "agent-composer-model-slot");
        let idle_usage = bounds_of(window, "agent-context-usage");
        let idle_ring = bounds_of(window, "agent-composer-context");
        let idle_percent = bounds_of(window, "agent-composer-context-percent");
        let idle_action = bounds_of(window, "agent-composer-action-slot");
        let (border, frame_padding) = window.update(|_, cx| {
            let style = &cx.global::<AppTheme>().style;
            (style.border.width, style.space.field_detail_gap)
        });
        let leading_inset = idle_frame.left() + border + frame_padding;
        assert!((idle_model.left() - leading_inset).abs() <= px(1.));
        assert!((idle_usage.left() - leading_inset).abs() <= px(1.));
        assert!((idle_usage.left() - idle_model.left()).abs() <= px(1.));
        assert!(idle_percent.size.width > Pixels::ZERO);
        assert!(idle_percent.left() >= idle_ring.right());
        assert!(idle_percent.right() <= idle_usage.right());
        assert!(idle_action.left() >= idle_usage.right());
        assert!(idle_action.right() <= idle_frame.right());
        assert!(
            idle_usage.right() < idle_action.left(),
            "the compact usage hit area does not span the empty row"
        );

        composer.update_in(window, |composer, _window, cx| composer.set_running(true, cx));
        settle(window);
        let busy_frame = bounds_of(window, "agent-composer-frame");
        let busy_usage = bounds_of(window, "agent-context-usage");
        let busy_ring = bounds_of(window, "agent-composer-context");
        let busy_percent = bounds_of(window, "agent-composer-context-percent");
        let busy_action = bounds_of(window, "agent-composer-action-slot");
        assert!(busy_percent.size.width > Pixels::ZERO);
        assert!(busy_percent.right() <= busy_usage.right());
        assert!(busy_action.left() >= busy_usage.right());
        assert!(
            (busy_usage.left() - idle_usage.left()).abs() <= px(1.)
                && (busy_ring.left() - idle_ring.left()).abs() <= px(1.)
                && (busy_percent.left() - idle_percent.left()).abs() <= px(1.),
            "busy actions keep the compact usage indicator at the leading inset"
        );
        assert_eq!(busy_usage.size.width, idle_usage.size.width);
        assert!(
            (busy_frame.right() - border - frame_padding - busy_action.right()).abs() <= px(1.),
            "busy actions keep their full width before the percentage is dropped"
        );
        assert_eq!(
            busy_frame.size.height, idle_frame.size.height,
            "showing the usage percentage adds no height"
        );

        composer.update_in(window, |composer, _window, cx| composer.set_stopping(true, cx));
        settle(window);
        let stopping_frame = bounds_of(window, "agent-composer-frame");
        let stopping_usage = bounds_of(window, "agent-context-usage");
        let stopping_ring = bounds_of(window, "agent-composer-context");
        let stopping_percent = bounds_of(window, "agent-composer-context-percent");
        let stopping_action = bounds_of(window, "agent-composer-action-slot");
        assert!(
            (stopping_usage.left() - idle_usage.left()).abs() <= px(1.)
                && (stopping_ring.left() - idle_ring.left()).abs() <= px(1.)
                && (stopping_percent.left() - idle_percent.left()).abs() <= px(1.),
            "stopping actions keep the compact usage indicator at the leading inset"
        );
        assert_eq!(stopping_usage.size.width, idle_usage.size.width);
        assert!(stopping_action.left() >= stopping_usage.right());
        assert!(
            (stopping_frame.right() - border - frame_padding - stopping_action.right()).abs()
                <= px(1.),
            "stopping actions stay anchored at the trailing edge"
        );
        assert_eq!(stopping_frame.size.height, idle_frame.size.height);
    }

    #[gpui_kit::test]
    fn composer_compact_busy_toolbar_fits_a_narrow_panel_at_large_text(cx: &mut TestAppContext) {
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        install_test_theme(cx);
        cx.update(|cx| {
            gpui_kit::component::Theme::update(cx, |theme| theme.font_size = px(17.5));
        });
        let (composer, window) = composer_at_width(cx, px(320.));
        configure_toolbar_models(&composer, window);
        composer.update_in(window, |composer, _window, cx| {
            composer.set_running(true, cx);
            composer.set_stopping(true, cx);
        });
        settle(window);
        let frame = bounds_of(window, "agent-composer-frame");
        let model = bounds_of(window, "agent-composer-model-slot");
        let reasoning = bounds_of(window, "agent-composer-reasoning-slot");
        let permission = bounds_of(window, "agent-composer-permission-slot");
        let readout = bounds_of(window, "agent-context-usage");
        let action = bounds_of(window, "agent-composer-action-slot");
        let (border, frame_padding) = window.update(|_, cx| {
            let style = &cx.global::<AppTheme>().style;
            (style.border.width, style.space.field_detail_gap)
        });
        let inner_left = frame.left() + border;
        let inner_right = frame.right() - border;
        assert_eq!(model.top(), reasoning.top());
        assert_eq!(model.top(), permission.top());
        assert!(reasoning.left() >= model.right());
        assert!(permission.left() >= reasoning.right());
        assert!(action.top() >= reasoning.bottom());
        assert!((model.left() - (inner_left + frame_padding)).abs() <= px(1.));
        assert!((permission.right() - (inner_right - frame_padding)).abs() <= px(1.));
        assert!((readout.left() - (inner_left + frame_padding)).abs() <= px(1.));
        assert!(action.left() >= readout.right());
        assert!((action.right() - (inner_right - frame_padding)).abs() <= px(1.));
        assert!(action.size.width > Pixels::ZERO);
        assert!(permission.size.width > Pixels::ZERO);
        assert!(readout.size.width > Pixels::ZERO);
        assert!(
            window.update(|window, _| window
                .try_find("agent-composer-context-percent")
                .is_none()),
            "large text drops the percentage before the actions can overflow"
        );
        assert!(action.bottom() <= frame.bottom() - border - frame_padding + px(1.));
    }

    #[gpui_kit::test]
    fn pending_reference_tray_shares_the_composer_frame(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(360.));
        composer.update_in(window, |composer, _, cx| {
            composer.seed_default_mention("@{linxiao}", "林霄", cx);
        });
        settle(window);
        let frame = bounds_of(window, "agent-composer-frame");
        let input = bounds_of(window, "agent-composer-input");
        let chip = window.update(|window, _| {
            window
                .find("composer-mention-chip-@{linxiao}")
                .bounds()
        });
        assert!(
            chip.top() >= frame.top() && chip.bottom() <= input.top(),
            "the pending reference tray sits inside the single frame above the input: {chip:?}"
        );
        assert!(
            chip.left() >= frame.left() && chip.right() <= frame.right(),
            "the tray shares the frame insets instead of drawing a second field"
        );
    }

    #[gpui_kit::test]
    fn mention_picker_stays_anchored_below_a_tall_narrow_composer(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(320.));
        composer.update_in(window, |composer, window, cx| {
            composer.seed_default_mention("@{linxiao}", "林霄", cx);
            composer.set_value("line\n".repeat(12), window, cx);
        });
        settle(window);
        composer.update_in(window, |composer, _window, cx| {
            composer.mention.refresh(
                vec![MentionCandidate::symbol_fixture("Hero", "entity/hero")],
                0..2,
            );
            composer.mention_context = Some(MentionContext::Trigger(AtTrigger {
                kind: AtTriggerKind::Unified,
                query: "a".to_owned(),
                range: 0..2,
            }));
            cx.notify();
        });
        settle(window);
        let frame = bounds_of(window, "agent-composer-frame");
        let picker = bounds_of(window, "agent-composer-mention");
        let gap = window.update(|_, cx| cx.global::<AppTheme>().style.space.control_gap);
        assert!((picker.top() - (frame.bottom() + gap)).abs() <= px(1.));
        assert!((picker.left() - frame.left()).abs() <= px(1.));
        assert!((picker.right() - frame.right()).abs() <= px(1.));
    }

    #[gpui_kit::test]
    fn composer_frame_stops_at_the_row_cap_and_shrinks_when_cleared(cx: &mut TestAppContext) {
        let (composer, window) = assistant_width_composer(cx);
        settle(window);
        let metrics = composer_line_metrics(window);
        let cap = metrics.line_height * COMPOSER_MAX_ROWS as f32 + metrics.vertical_padding * 2.;

        let long_text = "paragraph\n\n".repeat(24);
        composer.update_in(window, |composer, window, cx| {
            composer.set_value(long_text.clone(), window, cx);
        });
        settle(window);
        let capped_frame = height_of(window, "agent-composer-frame");
        let capped_input = height_of(window, "agent-composer-input");
        let capped_measured = measured_input_height(&composer, window);
        let capped_editor = height_of(window, "rich-text-editor");
        assert!(
            capped_measured > cap,
            "long content measures past the eight-row cap: {capped_measured:?} vs {cap:?}"
        );
        assert!(
            (capped_input - cap).abs() <= px(1.),
            "the composer input stops at the eight-row cap: {capped_input:?} vs {cap:?}"
        );
        assert!(
            capped_editor > capped_input,
            "content taller than the input scrolls inside it: {capped_editor:?} vs {capped_input:?}"
        );

        let viewport = composer.read_with(window, |composer, _| composer.input_scroll.bounds());
        let editor_top = window.update(|window, _| window.find("rich-text-editor").bounds().top());
        window.simulate_event(ScrollEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), -metrics.line_height * 2.)),
            ..Default::default()
        });
        draw(window);
        let scrolled_top =
            window.update(|window, _| window.find("rich-text-editor").bounds().top());
        assert!(
            scrolled_top < editor_top,
            "the capped composer scrolls its content: {scrolled_top:?} vs {editor_top:?}"
        );
        assert!(
            (height_of(window, "agent-composer-input") - cap).abs() <= px(1.)
                && (height_of(window, "agent-composer-frame") - capped_frame).abs() <= px(1.),
            "scrolling inside the capped composer keeps the frame height"
        );

        composer.update_in(window, |composer, window, cx| {
            composer.set_value("", window, cx);
        });
        settle(window);
        let cleared_input = height_of(window, "agent-composer-input");
        let cleared_measured = measured_input_height(&composer, window);
        assert_eq!(
            composer.read_with(window, |composer, _| composer.input_scroll.offset().y),
            Pixels::ZERO,
            "clearing the text drops the stale scroll offset"
        );
        assert!(
            (cleared_input - metrics.input_height).abs() <= px(1.),
            "clearing the content returns the input to one row: {cleared_input:?} vs {:?}",
            metrics.input_height
        );
        assert!(
            (cleared_measured - metrics.input_height).abs() <= px(1.),
            "the cleared measurement returns to one row: {cleared_measured:?} vs {:?}",
            metrics.input_height
        );
    }

    #[gpui_kit::test]
    fn composer_reveals_the_caret_moved_below_the_capped_rows(cx: &mut TestAppContext) {
        let (composer, window) = assistant_width_composer(cx);
        settle(window);
        let long_text = (0..24)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        composer.update_in(window, |composer, window, cx| {
            composer.set_value(long_text, window, cx);
            composer.focus(window, cx);
        });
        settle(window);

        let downs = (0..COMPOSER_MAX_ROWS + 1)
            .map(|_| "down")
            .collect::<Vec<_>>()
            .join(" ");
        window.simulate_keystrokes(&downs);
        settle(window);

        let viewport = composer.read_with(window, |composer, _| composer.input_scroll.bounds());
        let caret = composer_caret_bounds(&composer, window).expect("the moved caret");
        assert!(
            caret.top() >= viewport.top() - px(1.) && caret.bottom() <= viewport.bottom() + px(1.),
            "the caret below the visible rows scrolls back into view: {caret:?} inside {viewport:?}"
        );
    }

    fn model_selection(provider_id: &str, model_id: &str) -> app::ModelSelection {
        app::ModelSelection::new(
            provider_id,
            app::Protocol::OpenAiCompletions,
            model_id,
            128_000,
            4_096,
        )
        .with_connection_revision("test-revision")
    }

    #[gpui_kit::test]
    fn set_models_restores_preferred_model_efforts_and_default_effort(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let (host, window) = cx.add_window_view(|window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            AssistantWidthHost {
                composer,
                width: px(720.),
            }
        });
        let composer = host.read_with(window, |host, _| host.composer.clone());
        let levels = vec![
            app::ThinkingLevel::Off,
            app::ThinkingLevel::Low,
            app::ThinkingLevel::High,
        ];
        let models = vec![
            ComposerModel::new(
                "Provider A · Model A",
                model_selection("provider-a", "model-a"),
                levels.clone(),
            ),
            ComposerModel::new(
                "Provider B · Model B",
                model_selection("provider-b", "model-b"),
                levels,
            ),
        ];
        let mut efforts = BTreeMap::new();
        efforts.insert(
            agent_model_key("provider-b", "model-b"),
            Some(app::ThinkingLevel::High),
        );
        efforts.insert(
            AGENT_DEFAULT_MODEL_KEY.to_owned(),
            Some(app::ThinkingLevel::Low),
        );
        composer.update_in(window, |composer, _window, cx| {
            composer.set_models(models, Some(("provider-b", "model-b")), &efforts, cx);
        });
        composer.read_with(window, |composer, _| {
            assert_eq!(composer.selected_model, Some(1));
            assert_eq!(
                composer.models[1].selection.thinking_level,
                Some(app::ThinkingLevel::High)
            );
            assert_eq!(composer.models[0].selection.thinking_level, None);
            assert_eq!(
                composer.default_thinking_level,
                Some(app::ThinkingLevel::Low)
            );
        });

        composer.update_in(window, |composer, _window, cx| {
            composer.apply_preferred_selection(None, &efforts, cx);
        });
        composer.read_with(window, |composer, _| {
            assert_eq!(composer.selected_model, None);
            assert_eq!(
                composer.default_thinking_level,
                Some(app::ThinkingLevel::Low)
            );
        });

        composer.update_in(window, |composer, _window, cx| {
            composer.select_reasoning_level(Some(app::ThinkingLevel::High), cx);
        });
        composer.read_with(window, |composer, _| {
            assert_eq!(composer.selected_model, None);
            assert_eq!(
                composer.default_thinking_level,
                Some(app::ThinkingLevel::High)
            );
        });

        let refreshed = vec![
            ComposerModel::new(
                "Provider B · Model B",
                model_selection("provider-b", "model-b"),
                vec![
                    app::ThinkingLevel::Off,
                    app::ThinkingLevel::Low,
                    app::ThinkingLevel::High,
                ],
            ),
            ComposerModel::new(
                "Provider A · Model A",
                model_selection("provider-a", "model-a"),
                vec![
                    app::ThinkingLevel::Off,
                    app::ThinkingLevel::Low,
                    app::ThinkingLevel::High,
                ],
            ),
        ];
        composer.update_in(window, |composer, _window, cx| {
            composer.select_model(1, cx);
        });
        composer.read_with(window, |composer, _| {
            assert_eq!(composer.selected_model, Some(1));
        });
        composer.update_in(window, |composer, _window, cx| {
            composer.set_models(refreshed, None, &efforts, cx);
        });
        composer.read_with(window, |composer, _| {
            assert_eq!(composer.selected_model, Some(0));
            assert_eq!(
                composer.models[0].selection.thinking_level,
                Some(app::ThinkingLevel::High)
            );
            assert_eq!(composer.models[1].selection.thinking_level, None);
        });
    }

    #[gpui_kit::test]
    fn refresh_selection_uses_the_current_connection_revision_and_saved_thinking_level(
        cx: &mut TestAppContext,
    ) {
        install_test_theme(cx);
        let (composer, window) = composer_at_width(cx, px(720.));
        let kept = app::ModelSelection::new(
            "local-test",
            app::Protocol::OpenAiCompletions,
            "kept-model",
            128_000,
            4_096,
        )
        .with_connection_revision("old")
        .with_thinking(app::ThinkingLevel::High);
        let removed = app::ModelSelection::new(
            "local-test",
            app::Protocol::OpenAiCompletions,
            "removed-model",
            128_000,
            4_096,
        )
        .with_connection_revision("old");
        composer.update_in(window, |composer, _window, cx| {
            composer.set_models(
                vec![
                    ComposerModel::new(
                        "Kept",
                        kept,
                        vec![app::ThinkingLevel::Off, app::ThinkingLevel::High],
                    ),
                    ComposerModel::new(
                        "Removed",
                        removed.clone(),
                        vec![app::ThinkingLevel::Off],
                    ),
                ],
                Some(("local-test", "kept-model")),
                &BTreeMap::new(),
                cx,
            );
            let saved = composer.selection().expect("saved selection");
            assert_eq!(saved.connection_revision, "old");
            assert_eq!(saved.thinking_level, Some(app::ThinkingLevel::High));
            let current = app::ModelSelection::new(
                "local-test",
                app::Protocol::OpenAiCompletions,
                "kept-model",
                128_000,
                4_096,
            )
            .with_connection_revision("new");
            composer.set_models(
                vec![ComposerModel::new(
                    "Kept",
                    current,
                    vec![app::ThinkingLevel::Off, app::ThinkingLevel::High],
                )],
                Some(("local-test", "kept-model")),
                &BTreeMap::new(),
                cx,
            );
            let refreshed = composer
                .refresh_selection(&saved)
                .expect("refreshed selection");
            assert_eq!(refreshed.connection_revision, "new");
            assert_eq!(refreshed.thinking_level, Some(app::ThinkingLevel::High));
            assert!(composer.refresh_selection(&removed).is_none());
        });
    }

    #[test]
    fn plugin_command_effect_maps_all_three_results_and_failures() {
        assert_eq!(
            plugin_command_effect(Ok(app::AssistantCommandResult::None)),
            PluginCommandEffect::Clear
        );
        assert_eq!(
            plugin_command_effect(Ok(app::AssistantCommandResult::InsertText(
                "draft".to_owned()
            ))),
            PluginCommandEffect::Replace("draft".to_owned())
        );
        assert_eq!(
            plugin_command_effect(Ok(app::AssistantCommandResult::Toast(
                "done".to_owned()
            ))),
            PluginCommandEffect::Toast("done".to_owned())
        );
        assert_eq!(
            plugin_command_effect(Err(app::AssistantCommandError::Busy)),
            PluginCommandEffect::Busy
        );
        assert_eq!(
            plugin_command_effect(Err(app::AssistantCommandError::Unavailable)),
            PluginCommandEffect::Unavailable
        );
        assert_eq!(
            plugin_command_effect(Err(app::AssistantCommandError::ArgsTooLong)),
            PluginCommandEffect::ArgsTooLong
        );
        assert!(matches!(
            plugin_command_effect(Err(app::AssistantCommandError::Failed(app::AppError::from(
                app::AgentError::Cancelled
            )))),
            PluginCommandEffect::Error(_)
        ));
    }

    #[test]
    fn plugin_command_parsing_uses_the_command_line_and_args() {
        let commands = vec![PluginCommand::new(
            "Prompt Kit",
            "prompt-kit",
            "mode",
            "Switch mode",
            "Switch modes",
        )];
        let text = "  /prompt-kit:mode dark  \n";
        let parsed = parse_plugin_command(text, &commands).expect("plugin command");
        assert_eq!(parsed.short_name, "prompt-kit");
        assert_eq!(parsed.name, "mode");
        assert_eq!(parsed.args, "dark");
        assert_eq!(&text[parsed.range.clone()], parsed.line.as_str());
        assert_eq!(parsed.line, "/prompt-kit:mode dark  ");
        assert!(parse_plugin_command("/prompt-kit:modes", &commands).is_none());
        assert!(parse_plugin_command("/prompt-kit:mode dark\nnext line", &commands).is_none());
        assert!(parse_plugin_command("check /prompt-kit:mode", &commands).is_none());
        assert!(parse_plugin_command("/helper:mode", &commands).is_none());
    }

    #[test]
    fn plugin_command_matches_command_label_plugin_and_description() {
        let commands = vec![PluginCommand::new(
            "Prompt Kit",
            "prompt-kit",
            "mode",
            "Switch mode",
            "Switch strict and creative writing modes",
        )];
        let all = matches_plugin_command(&commands, "");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].label(), "Switch mode");
        assert_eq!(all[0].address(), "/prompt-kit:mode");
        assert_eq!(all[0].insert_text(), "/prompt-kit:mode ");
        assert_eq!(all[0].preview(), "Switch strict and creative writing modes");
        let accessible = all[0].accessibility_label();
        assert!(accessible.contains("Switch mode"));
        assert!(accessible.contains("/prompt-kit:mode"));
        assert!(accessible.contains("Prompt Kit"));
        assert_eq!(matches_plugin_command(&commands, "prompt-kit:mode").len(), 1);
        assert_eq!(matches_plugin_command(&commands, "Prompt Kit").len(), 1);
        assert_eq!(matches_plugin_command(&commands, "creative").len(), 1);
        assert!(matches_plugin_command(&commands, "unrelated").is_empty());
    }

    #[test]
    fn plugin_command_text_replacement_requires_an_unchanged_command_line() {
        let commands = vec![PluginCommand::new(
            "Prompt Kit",
            "prompt-kit",
            "mode",
            "Switch mode",
            "Switch modes",
        )];
        let text = "/prompt-kit:mode dark";
        let parsed = parse_plugin_command(text, &commands).expect("plugin command");
        let pending = PendingCommand {
            original_text: text.to_owned(),
            range: parsed.range.clone(),
            line: parsed.line.clone(),
        };
        assert_eq!(
            apply_plugin_command_text(text, &pending, ""),
            Some(String::new())
        );
        assert_eq!(
            apply_plugin_command_text(text, &pending, "new draft"),
            Some("new draft".to_owned())
        );
        assert_eq!(
            apply_plugin_command_text("/prompt-kit:mode light", &pending, "new draft"),
            None
        );
    }
}
