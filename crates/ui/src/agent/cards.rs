use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::{AppHandle, AssetType, WorkspacePath};
use gpui_kit::Size as GeometrySize;
use gpui_kit::base::{ElementExt as _, Scrollbar, ScrollbarMode};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::agent::markdown_block::{
    ChatTextSelectionHandle, render_markdown_block_with_selection, selectable_alert,
    styled_plain_text,
};
use crate::agent::tool_details::{SkillRead, ToolPresentation, fence_for, single_line_summary};
use crate::agent::transcript::{
    TranscriptModel, TRANSCRIPT_USER_BUBBLE_WIDTH_RATIO, readable_references_text,
};
use crate::builtin_names::{builtin_skill_description, builtin_skill_name};
use crate::design::icons::{Concept, concept, status};
use crate::design::media::attachment::AttachmentChip;
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult};
use crate::design::{
    DiffLine, DiffLineTone, DiffView, Disclosure, IconButton, ScrollRegion, StatusBadge,
    StatusBadgeVariant, StatusDot, StatusTone, Surface, SurfaceVariant, ToggleChip,
    action_button, action_button_sized, contain_vertical_scroll, persistent_scroll_handle,
    scaled, typography,
};

pub const COMMAND_OUTPUT_MAX_LINES: usize = 200;
pub const MESSAGE_IMAGE_MAX_WIDTH: f32 = 320.;
pub const MESSAGE_IMAGE_MAX_HEIGHT: f32 = 240.;
const MESSAGE_IMAGE_FALLBACK_ASPECT: f32 = 4. / 3.;

type MentionSelectHandler = Rc<dyn Fn(app::AgentMention, &mut Window, &mut App)>;
pub(crate) type SkillOpenHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub(crate) struct ToolRewriteDisplay {
    pub(crate) tool_call_id: String,
    pub(crate) plugin_id: String,
    pub(crate) original_text: Option<String>,
    pub(crate) rewritten_text: Option<String>,
    pub(crate) show_rewritten: bool,
    pub(crate) on_toggle: Rc<dyn Fn(&mut Window, &mut App)>,
}

#[derive(Clone)]
pub(crate) struct RewriteDisclosure {
    pub(crate) expanded: bool,
    pub(crate) transcript: WeakEntity<TranscriptModel>,
    pub(crate) entry_id: SharedString,
}

pub fn visible_tail<T>(lines: &[T], limit: usize) -> &[T] {
    let start = lines.len().saturating_sub(limit);
    &lines[start..]
}

fn attachment_asset_type(mime_type: &str) -> AssetType {
    if mime_type.starts_with("image/") {
        AssetType::Image
    } else if mime_type.starts_with("video/") {
        AssetType::Video
    } else if mime_type.starts_with("audio/") {
        AssetType::Audio
    } else if mime_type.starts_with("text/")
        || mime_type.contains("json")
        || mime_type.contains("xml")
    {
        AssetType::Document
    } else {
        AssetType::Other
    }
}

pub(crate) fn attachment_item(id: impl Into<ElementId>, attachment: &app::Attachment) -> MediaItem {
    let asset_type = attachment_asset_type(attachment.mime_type());
    let source = WorkspacePath::parse(attachment.path())
        .map(MediaSource::ProjectFile)
        .unwrap_or(MediaSource::Placeholder(MediaState::Missing));
    MediaItem::new(id, attachment.name().to_owned(), asset_type, source)
}

pub(crate) fn message_image_request(item: &MediaItem, scale: f32) -> ThumbnailRequest {
    ThumbnailRequest::new(
        item.clone(),
        GeometrySize {
            width: px(MESSAGE_IMAGE_MAX_WIDTH),
            height: px(MESSAGE_IMAGE_MAX_HEIGHT),
        },
        scale,
        MediaFit::Contain,
        DecodeTier::Thumbnail,
    )
}

fn fitted_frame(width: u32, height: u32) -> (f32, f32) {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let scale = (MESSAGE_IMAGE_MAX_WIDTH / width)
        .min(MESSAGE_IMAGE_MAX_HEIGHT / height)
        .min(1.);
    (width * scale, height * scale)
}

pub(crate) fn message_images(view: &app::UserMessageView) -> Vec<(ElementId, MediaItem)> {
    view.attachments
        .iter()
        .filter(|attachment| attachment_asset_type(attachment.mime_type()) == AssetType::Image)
        .enumerate()
        .map(|(index, attachment)| {
            let id = ElementId::Name(format!("agent-image-{}-{index}", view.id).into());
            (id.clone(), attachment_item(id, attachment))
        })
        .collect()
}

fn surface_inset(cx: &App) -> Surface {
    let theme = cx.global::<AppTheme>();
    Surface::new()
        .variant(SurfaceVariant::Inset)
        .padding(theme.style.space.panel_padding)
}

pub(crate) fn copy_action(
    id: impl Into<ElementId>,
    text: impl Fn(&App) -> String + 'static,
) -> IconButton {
    IconButton::new(
        id,
        concept(Concept::Copy),
        t!("agent.message.copy").into_owned(),
    )
    .with_size(Size::Small)
    .confirming(concept(Concept::Copied))
    .on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text(cx)));
    })
}

pub(crate) fn user_message_copy_payload(view: &app::UserMessageView) -> SharedString {
    SharedString::from(view.content.clone())
}

fn attachment_frame(
    id: ElementId,
    item: MediaItem,
    presentation: Option<ThumbnailPresentation>,
    images: Rc<Vec<MediaItem>>,
    index: usize,
    app: &AppHandle,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let focus_ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
    let (width, height) = presentation
        .as_ref()
        .and_then(|presentation| presentation.image_metadata())
        .map(|metadata| {
            let (width, height) = metadata.dimensions();
            fitted_frame(width, height)
        })
        .unwrap_or((
            MESSAGE_IMAGE_MAX_WIDTH,
            MESSAGE_IMAGE_MAX_WIDTH / MESSAGE_IMAGE_FALLBACK_ASPECT,
        ));
    let mut frame = MediaFrame::new(id.clone(), item.source().clone())
        .asset_type(item.asset_type())
        .fit(MediaFit::Contain)
        .paint_size(Some(GeometrySize {
            width: px(width),
            height: px(height),
        }));
    if let Some(presentation) = presentation {
        frame = frame.presentation(presentation);
    }
    let label = item.label().clone();
    let app = app.clone();
    div()
        .id(ElementId::NamedChild(Arc::new(id), "open-viewer".into()))
        .max_w(px(MESSAGE_IMAGE_MAX_WIDTH))
        .max_h(px(MESSAGE_IMAGE_MAX_HEIGHT))
        .overflow_hidden()
        .role(Role::Button)
        .tab_index(0)
        .aria_label(label)
        .focus_visible(move |style| style.shadow(focus_ring))
        .cursor_default()
        .on_click(move |_, window, cx| {
            let outcome = MediaViewer::open(
                app.clone(),
                images.as_ref().clone(),
                index,
                None,
                window,
                cx,
            );
            if !matches!(outcome, ViewerOpenResult::Opened) {
                logging::debug!(outcome = ?outcome, "message image viewer did not open");
            }
        })
        .child(frame)
        .into_any_element()
}

fn render_attachments(
    view: &app::UserMessageView,
    thumbnails: &Entity<ThumbnailCache>,
    app: &AppHandle,
    scale: f32,
    cx: &App,
) -> Option<AnyElement> {
    if view.attachments.is_empty() {
        return None;
    }
    let theme = cx.global::<AppTheme>();
    let images = Rc::new(
        message_images(view)
            .into_iter()
            .map(|(_, item)| item)
            .collect::<Vec<_>>(),
    );
    let mut image_index = 0;
    let children = view
        .attachments
        .iter()
        .enumerate()
        .map(|(position, attachment)| {
            let asset_type = attachment_asset_type(attachment.mime_type());
            if asset_type == AssetType::Image {
                let index = image_index;
                image_index += 1;
                let id = ElementId::Name(format!("agent-image-{}-{index}", view.id).into());
                let item = attachment_item(id.clone(), attachment);
                let request = message_image_request(&item, scale);
                let presentation = thumbnails.read(cx).presentation(&request);
                attachment_frame(id, item, Some(presentation), images.clone(), index, app, cx)
            } else {
                let id = ElementId::Name(format!("agent-attachment-{}-{position}", view.id).into());
                AttachmentChip::new(id.clone(), attachment_item(id, attachment))
                    .with_size(Size::Small)
                    .into_any_element()
            }
        })
        .collect::<Vec<_>>();
    Some(
        h_flex()
            .w_full()
            .justify_end()
            .flex_wrap()
            .gap(theme.style.space.control_gap)
            .children(children)
            .into_any_element(),
    )
}

fn render_mentions(
    mentions: &[app::AgentMention],
    on_mention: Option<MentionSelectHandler>,
    cx: &App,
) -> Option<AnyElement> {
    if mentions.is_empty() {
        return None;
    }
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    Some(
        h_flex()
            .flex_wrap()
            .gap_1()
            .children(mentions.iter().map(|mention| {
                let icon = match &mention.source {
                    app::MentionSource::Canvas { .. } => concept(Concept::Canvas),
                    app::MentionSource::Asset { .. } => concept(Concept::AssetLibrary),
                    app::MentionSource::Template { .. } => concept(Concept::Document),
                };
                let chip = Tag::new()
                    .outline()
                    .with_size(Size::Small)
                    .child(Icon::new(icon).with_size(Size::XSmall))
                    .child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(mention.label.clone()),
                    );
                let id = ElementId::Name(format!("agent-mention-{}", mention.id).into());
                let target = mention.clone();
                match on_mention.clone() {
                    Some(handler) => action_button_sized(id, true, Size::Small, cx)
                        .ghost()
                        .p_0()
                        .accessibility_label(mention.label.clone())
                        .on_click(move |_, window, cx| {
                            handler(target.clone(), window, cx);
                        })
                        .child(chip)
                        .into_any_element(),
                    None => chip.into_any_element(),
                }
            }))
            .into_any_element(),
    )
}

pub fn render_user_message(
    view: &app::UserMessageView,
    thumbnails: &Entity<ThumbnailCache>,
    app: &AppHandle,
    on_mention: Option<MentionSelectHandler>,
    scale: f32,
    cx: &App,
) -> AnyElement {
    render_user_message_with_snapshot(
        view,
        thumbnails,
        app,
        on_mention,
        scale,
        None,
        None,
        None,
        cx,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The user bubble keeps its view, media cache, host, mention handler, scale, snapshot, selection and rewrite disclosure explicit."
)]
pub(crate) fn render_user_message_with_snapshot(
    view: &app::UserMessageView,
    thumbnails: &Entity<ThumbnailCache>,
    app: &AppHandle,
    on_mention: Option<MentionSelectHandler>,
    scale: f32,
    snapshot: Option<&project_model::SemanticSnapshot>,
    selection: Option<&ChatTextSelectionHandle>,
    rewrite: Option<RewriteDisclosure>,
    cx: &App,
) -> AnyElement {
    let content = readable_references_text(&view.content, snapshot);
    let theme = cx.global::<AppTheme>();
    let attachments = render_attachments(view, thumbnails, app, scale, cx);
    let has_text = !content.trim().is_empty();
    let mentions = render_mentions(&view.mentions, on_mention, cx);
    let has_bubble = has_text || !view.mentions.is_empty();
    let bubble = has_bubble.then(|| {
        v_flex()
            .max_w(relative(TRANSCRIPT_USER_BUBBLE_WIDTH_RATIO))
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .px(theme.style.space.section_gap)
            .py(theme.style.space.control_gap + theme.style.space.field_detail_gap)
            .rounded(theme.style.radius.card)
            .bg(theme.colors.surface.panel.blend(theme.colors.accent.subtle))
            .children(mentions)
            .when(has_text, |bubble| {
                bubble.child(div().min_w_0().child(
                    styled_plain_text(
                        ElementId::Name(format!("agent-user-message-{}-text", view.id).into()),
                        SharedString::from(content),
                        TypographyRole::Body,
                        theme.colors.text.primary,
                        selection,
                        cx,
                    )
                    .fit_content(),
                ))
            })
            .into_any_element()
    });
    let rewrite = rewrite
        .filter(|_| !view.rewritten_by.is_empty())
        .map(|rewrite| render_rewrite_disclosure(view, rewrite, selection, cx));
    v_flex()
        .w_full()
        .min_w_0()
        .items_end()
        .gap(theme.style.space.control_gap)
        .when_some(bubble, |column, bubble| column.child(bubble))
        .when_some(rewrite, |column, rewrite| column.child(rewrite))
        .when_some(attachments, |column, attachments| column.child(attachments))
        .into_any_element()
}

fn rewrite_label(rewrites: &[app::RewriteInfo]) -> String {
    let names = rewrites
        .iter()
        .map(|rewrite| rewrite.plugin_name.as_str())
        .collect::<Vec<_>>()
        .join(if rust_i18n::locale().starts_with("zh") {
            "、"
        } else {
            ", "
        });
    t!("agent.plugin.rewritten_by", plugin = names).into_owned()
}

fn render_rewrite_disclosure(
    view: &app::UserMessageView,
    rewrite: RewriteDisclosure,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let label = SharedString::from(rewrite_label(&view.rewritten_by));
    let summary = h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(theme.style.space.field_detail_gap)
        .child(
            Icon::new(concept(Concept::Edit))
                .with_size(Size::Small)
                .text_color(theme.colors.text.muted),
        )
        .child(
            typography(div().min_w_0().truncate(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(label),
        )
        .into_any_element();
    let original = view.original.clone().filter(|text| !text.is_empty());
    let body = original.map(|original| {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("agent.plugin.original").into_owned()),
            )
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(theme.style.space.control_gap)
                    .w_full()
                    .min_w_0()
                    .child(
                        styled_plain_text(
                            ElementId::Name(format!("agent-rewrite-original-{}", view.id).into()),
                            SharedString::from(original),
                            TypographyRole::Body,
                            theme.colors.text.secondary,
                            selection,
                            cx,
                        )
                        .fit_content(),
                    ),
            )
    });
    let container = v_flex()
        .w_full()
        .max_w(relative(TRANSCRIPT_USER_BUBBLE_WIDTH_RATIO))
        .min_w_0();
    match body {
        Some(body) => {
            let toggle_transcript = rewrite.transcript;
            let toggle_entry = rewrite.entry_id;
            container
                .child(
                    Disclosure::new(ElementId::Name(format!("agent-rewrite-{}", view.id).into()))
                        .with_size(Size::Small)
                        .expanded(rewrite.expanded)
                        .on_change(move |_, _, cx| {
                            if let Err(error) = toggle_transcript.update(cx, |model, cx| {
                                model.toggle_rewrite(toggle_entry.as_ref(), cx);
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "transcript released before rewrite toggle"
                                );
                            }
                        })
                        .summary(summary)
                        .child(body),
                )
                .into_any_element()
        }
        None => container.child(summary).into_any_element(),
    }
}

pub(crate) fn plugin_context_is_long(text: &str) -> bool {
    text.chars().count() > 280 || text.lines().count() > 4
}

pub(crate) fn render_plugin_context(
    entry_id: &SharedString,
    view: &app::PluginContextView,
    expanded: bool,
    transcript: &WeakEntity<TranscriptModel>,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let header = h_flex()
        .flex_1()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(
            Icon::new(concept(Concept::Plugins))
                .with_size(Size::Small)
                .text_color(theme.colors.text.secondary),
        )
        .child(
            typography(
                div().flex_1().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.secondary)
            .child(SharedString::from(
                t!(
                    "agent.plugin.context.source",
                    plugin = view.plugin_name.as_str()
                )
                .into_owned(),
            )),
        )
        .when(!view.consumed(), |row| {
            row.child(
                StatusBadge::new(
                    StatusTone::Warning,
                    t!("agent.plugin.context.pending").into_owned(),
                )
                .variant(StatusBadgeVariant::Soft),
            )
        });
    let text = div().min_w_0().child(
        styled_plain_text(
            ElementId::Name(format!("agent-plugin-context-text-{}", view.id).into()),
            SharedString::from(view.text.clone()),
            TypographyRole::Body,
            theme.colors.text.primary,
            selection,
            cx,
        )
        .fit_content(),
    );
    if plugin_context_is_long(&view.text) {
        let toggle_transcript = transcript.clone();
        let toggle_id = view.id.clone();
        surface_inset(cx)
            .child(
                Disclosure::new(ElementId::Name(
                    format!("agent-plugin-context-{}", entry_id).into(),
                ))
                .with_size(Size::Small)
                .expanded(expanded)
                .on_change(move |_, _, cx| {
                    if let Err(error) = toggle_transcript.update(cx, |model, cx| {
                        model.toggle_plugin_context(&toggle_id, cx);
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "transcript released before plugin context toggle"
                        );
                    }
                })
                .summary(header)
                .child(text),
            )
            .into_any_element()
    } else {
        surface_inset(cx)
            .child(header)
            .child(text)
            .into_any_element()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginToolApprovalSummary {
    pub(crate) plugin_name: String,
    pub(crate) plugin_id: String,
    pub(crate) tool: String,
    pub(crate) access: String,
    pub(crate) arguments_preview: String,
}

pub(crate) fn plugin_tool_access_label(access: app::ToolAccess) -> String {
    match access {
        app::ToolAccess::ReadOnly => t!("agent.approval.plugin_tool.read").into_owned(),
        app::ToolAccess::Mutating => t!("agent.approval.plugin_tool.write").into_owned(),
    }
}

pub(crate) fn plugin_tool_approval_summary(
    approval: &app::PluginToolApproval,
) -> PluginToolApprovalSummary {
    let arguments_preview = if approval.arguments_preview.trim().is_empty() {
        "{}".to_owned()
    } else {
        approval.arguments_preview.clone()
    };
    PluginToolApprovalSummary {
        plugin_name: approval.plugin_name.clone(),
        plugin_id: approval.plugin_id.clone(),
        tool: approval.tool.clone(),
        access: plugin_tool_access_label(approval.access),
        arguments_preview,
    }
}

fn tool_tone(status: app::ToolStatus) -> (StatusTone, SharedString) {
    match status {
        app::ToolStatus::Running => (
            StatusTone::Running,
            SharedString::from(t!("agent.tool.running").into_owned()),
        ),
        app::ToolStatus::Success => (
            StatusTone::Success,
            SharedString::from(t!("agent.tool.success").into_owned()),
        ),
        app::ToolStatus::Error => (
            StatusTone::Danger,
            SharedString::from(t!("agent.tool.error").into_owned()),
        ),
        app::ToolStatus::Interrupted => (
            StatusTone::Neutral,
            SharedString::from(t!("agent.tool.interrupted").into_owned()),
        ),
    }
}

pub fn render_thinking_pulse(entry_id: &SharedString, cx: &App, window: &Window) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let color = theme.colors.text.muted;
    let ambient = crate::motion::allows_ambient(cx) && window.is_window_active();
    let duration = theme.style.motion.normal * 4;
    h_flex()
        .items_center()
        .gap(theme.style.space.control_gap / 2.)
        .children((0..3).map(|index| {
            let dot = div()
                .size(px(3.))
                .rounded(theme.style.radius.full)
                .bg(color);
            if !ambient {
                return dot.opacity(0.4).into_any_element();
            }
            let offset = index as f32 / 3.;
            dot.with_animation(
                ElementId::Name(format!("agent-thinking-dot-{entry_id}-{index}").into()),
                Animation::new(duration).repeat(),
                move |dot, progress| {
                    let phase = (progress + offset).fract();
                    let lift = (phase * std::f32::consts::PI).sin();
                    dot.opacity(0.35 + 0.65 * lift)
                },
            )
            .into_any_element()
        }))
        .into_any_element()
}

pub(crate) fn thinking_label(duration: Option<Duration>, streaming: bool) -> String {
    if streaming {
        match duration {
            Some(duration) if duration.as_secs() >= 1 => t!(
                "agent.thinking.active_duration",
                duration = crate::format::thinking_duration(duration)
            )
            .into_owned(),
            _ => t!("agent.thinking.active").into_owned(),
        }
    } else {
        match duration {
            Some(duration) => t!(
                "agent.thinking.done",
                duration = crate::format::thinking_duration(duration)
            )
            .into_owned(),
            None => t!("agent.thinking.done_unknown").into_owned(),
        }
    }
}

pub(crate) fn render_thinking_row(
    entry_id: &SharedString,
    duration: Option<Duration>,
    streaming: bool,
    expanded: bool,
    transcript: &WeakEntity<TranscriptModel>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let label = thinking_label(duration, streaming);
    let leading = if streaming {
        render_thinking_pulse(entry_id, cx, window)
    } else {
        Icon::new(concept(Concept::Thinking))
            .with_size(Size::Small)
            .text_color(theme.colors.text.muted)
            .into_any_element()
    };
    let summary = h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(leading)
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(label)),
        );
    let toggle_transcript = transcript.clone();
    let toggle_entry = entry_id.clone();
    Disclosure::new(ElementId::Name(format!("agent-thinking-{entry_id}").into()))
        .with_size(Size::Small)
        .expanded(expanded)
        .on_change(move |_, _, cx| {
            if let Err(error) = toggle_transcript.update(cx, |model, cx| {
                model.toggle_thinking(toggle_entry.as_ref(), cx);
            }) {
                logging::warn!(reason = ?error, "transcript released before thinking toggle");
            }
        })
        .summary(summary)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The chunk keeps its parent, index, content, disclosure state, transcript and selection explicit."
)]
pub(crate) fn render_thinking_detail_chunk(
    parent_entry_id: &SharedString,
    chunk_ix: usize,
    content: &Arc<str>,
    show_more: bool,
    show_less: bool,
    transcript: &WeakEntity<TranscriptModel>,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let more_transcript = transcript.clone();
    let more_entry = parent_entry_id.clone();
    let less_transcript = transcript.clone();
    let less_entry = parent_entry_id.clone();
    let body = render_markdown_block_with_selection(
        ElementId::Name(format!("agent-thinking-md-{parent_entry_id}-{chunk_ix}").into()),
        content,
        true,
        selection,
        cx,
    );
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .pl(theme.style.space.panel_padding + theme.style.space.field_detail_gap)
        .child(body)
        .when(show_more, |column| {
            column.child(
                action_button_sized(
                    ElementId::Name(format!("agent-thinking-more-{parent_entry_id}").into()),
                    true,
                    Size::Small,
                    cx,
                )
                .ghost()
                .label(t!("agent.tool.show_more").into_owned())
                .on_click(move |_, _, cx| {
                    if let Err(error) = more_transcript.update(cx, |model, cx| {
                        model.show_more_thinking(more_entry.as_ref(), cx);
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "transcript released before thinking expand"
                        );
                    }
                }),
            )
        })
        .when(show_less, |column| {
            column.child(
                action_button_sized(
                    ElementId::Name(format!("agent-thinking-less-{parent_entry_id}").into()),
                    true,
                    Size::Small,
                    cx,
                )
                .ghost()
                .label(t!("agent.tool.show_less").into_owned())
                .on_click(move |_, _, cx| {
                    if let Err(error) = less_transcript.update(cx, |model, cx| {
                        model.show_less_thinking(less_entry.as_ref(), cx);
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "transcript released before thinking collapse"
                        );
                    }
                }),
            )
        })
        .into_any_element()
}

fn tool_display_name(name: &str) -> SharedString {
    let key = format!("agent.tool.name.{name}");
    let label = crate::i18n::localize_key(&key);
    if label == key || label.contains("translation missing") {
        SharedString::from(name.to_owned())
    } else {
        SharedString::from(label)
    }
}

fn skill_display_name(skill: &SkillRead) -> String {
    let fallback = skill.display_name.as_deref().unwrap_or(&skill.name);
    if skill
        .location
        .as_deref()
        .is_some_and(|location| location.starts_with("builtin://"))
    {
        builtin_skill_name(&skill.name, fallback)
    } else {
        fallback.to_owned()
    }
}

fn skill_description(skill: &SkillRead) -> Option<String> {
    let description = skill.description.as_deref()?;
    if skill
        .location
        .as_deref()
        .is_some_and(|location| location.starts_with("builtin://"))
    {
        Some(builtin_skill_description(&skill.name, description))
    } else {
        Some(description.to_owned())
    }
}

fn skill_summary(presentation: &ToolPresentation) -> SharedString {
    let names = presentation
        .skills
        .iter()
        .map(skill_display_name)
        .collect::<Vec<_>>();
    let text = match (names.as_slice(), presentation.skill_reference.as_deref()) {
        ([name], Some(reference)) => format!(
            "{} · {name} / {reference}",
            t!("agent.tool.read_skill.reference")
        ),
        ([name], None) => format!("{} · {name}", t!("agent.tool.name.read_skill")),
        (names, _) => {
            let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            let hidden = names.len().saturating_sub(3);
            let mut text = format!("{} · {shown}", t!("agent.tool.read_skill.many"));
            if hidden > 0 {
                text.push_str(&format!(" +{hidden}"));
            }
            text
        }
    };
    SharedString::from(text)
}

fn render_skill_cards(
    tool_id: &str,
    presentation: &ToolPresentation,
    on_open: Option<&SkillOpenHandler>,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    surface_inset(cx)
        .gap(theme.style.space.control_gap)
        .children(
            presentation
                .skills
                .iter()
                .enumerate()
                .map(|(index, skill)| {
                    let label = skill_display_name(skill);
                    let description = skill_description(skill);
                    let source = skill.location.as_ref().map(|location| {
                        if location.starts_with("builtin://") {
                            t!("agent.tool.read_skill.builtin").to_string()
                        } else {
                            location.clone()
                        }
                    });
                    let open = on_open
                        .filter(|_| {
                            skill
                                .location
                                .as_deref()
                                .is_some_and(|location| !location.starts_with("builtin://"))
                        })
                        .cloned()
                        .zip(skill.location.clone());
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(div().min_w_0().child(styled_plain_text(
                            ElementId::Name(
                                format!("agent-skill-name-{tool_id}-{index}").into(),
                            ),
                            SharedString::from(label),
                            TypographyRole::Control,
                            theme.colors.text.primary,
                            selection,
                            cx,
                        )))
                        .when_some(description, |row, description| {
                            row.child(div().min_w_0().child(styled_plain_text(
                                ElementId::Name(
                                    format!("agent-skill-description-{tool_id}-{index}").into(),
                                ),
                                SharedString::from(description),
                                TypographyRole::Metadata,
                                theme.colors.text.secondary,
                                selection,
                                cx,
                            )))
                        })
                        .when_some(source, |row, source| {
                            row.child(div().min_w_0().child(styled_plain_text(
                                ElementId::Name(
                                    format!("agent-skill-source-{tool_id}-{index}").into(),
                                ),
                                SharedString::from(
                                    t!(
                                        "agent.tool.read_skill.source",
                                        source = source.as_str()
                                    )
                                    .into_owned(),
                                ),
                                TypographyRole::Caption,
                                theme.colors.text.muted,
                                selection,
                                cx,
                            )))
                        })
                        .when_some(open, |row, (handler, location)| {
                            row.child(
                                action_button_sized(
                                    ElementId::Name(
                                        format!("agent-skill-open-{tool_id}-{index}").into(),
                                    ),
                                    true,
                                    Size::Small,
                                    cx,
                                )
                                .ghost()
                                .label(t!("agent.tool.read_skill.open").into_owned())
                                .on_click(move |_, window, cx| handler(&location, window, cx)),
                            )
                        })
                        .into_any_element()
                }),
        )
        .into_any_element()
}

fn localized_answer_label(label: &str) -> String {
    match label {
        "approve" => t!("agent.question.option.approve").into_owned(),
        "reject" => t!("agent.question.option.reject").into_owned(),
        "yes" => t!("agent.question.option.yes").into_owned(),
        "no" => t!("agent.question.option.no").into_owned(),
        other => other.to_owned(),
    }
}

fn render_asked_questions(
    tool_id: &str,
    presentation: &ToolPresentation,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    surface_inset(cx)
        .gap(theme.style.space.control_gap)
        .children(
            presentation
                .asked_questions
                .iter()
                .enumerate()
                .map(|(index, question)| {
                    let question_key = question
                        .id
                        .clone()
                        .unwrap_or_else(|| question.question.clone());
                    let mut card = v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.field_detail_gap)
                        .when(index > 0, |card| {
                            card.pt(theme.style.space.control_gap)
                                .border_t(theme.style.border.width)
                                .border_color(theme.border_hairline())
                        });
                    if let Some(header) = question.header.as_deref() {
                        card = card.child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    Tag::new().outline().with_size(Size::Small).child(
                                        typography(
                                            div(),
                                            TypographyRole::Metadata,
                                            size,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.primary)
                                        .child(SharedString::from(header.to_owned())),
                                    ),
                                ),
                        );
                    }
                    if !question.question.trim().is_empty() {
                        card = card.child(div().min_w_0().child(styled_plain_text(
                            ElementId::Name(
                                format!("agent-asked-question-{tool_id}-{question_key}").into(),
                            ),
                            SharedString::from(question.question.clone()),
                            TypographyRole::Body,
                            theme.colors.text.primary,
                            selection,
                            cx,
                        )));
                    }
                    let mut answers: Vec<(&'static str, String)> = Vec::new();
                    if !question.selected.is_empty() {
                        answers.push((
                            "selected",
                            question
                                .selected
                                .iter()
                                .map(|label| localized_answer_label(label))
                                .collect::<Vec<_>>()
                                .join(", "),
                        ));
                    }
                    if let Some(text) = question.text.as_deref() {
                        answers.push(("text", text.to_owned()));
                    }
                    if let Some(custom) = question.custom.as_deref() {
                        answers.push((
                            "custom",
                            t!("agent.question.summary.other", value = custom).into_owned(),
                        ));
                    }
                    if let Some(note) = question.note.as_deref() {
                        answers.push((
                            "note",
                            t!("agent.question.summary.note", value = note).into_owned(),
                        ));
                    }
                    if question.skipped {
                        answers.push(("skipped", t!("agent.question.summary.skipped").into_owned()));
                    }
                    for (answer_kind, answer) in answers {
                        card = card.child(div().min_w_0().child(styled_plain_text(
                            ElementId::Name(
                                format!(
                                    "agent-asked-answer-{tool_id}-{question_key}-{answer_kind}"
                                )
                                .into(),
                            ),
                            SharedString::from(answer),
                            TypographyRole::Body,
                            theme.colors.text.secondary,
                            selection,
                            cx,
                        )));
                    }
                    card.into_any_element()
                }),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "the tool card keeps its call, presentation, disclosure, transcript, skill, selection, rewrite and app context explicit."
)]
pub(crate) fn render_tool_call(
    tool: &app::ToolCallView,
    presentation: &ToolPresentation,
    expanded: bool,
    transcript: &WeakEntity<TranscriptModel>,
    on_open_skill: Option<SkillOpenHandler>,
    selection: Option<&ChatTextSelectionHandle>,
    plugin_rewrite: Option<ToolRewriteDisplay>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let (tone, status_label) = tool_tone(tool.status);
    let skill_read = !presentation.skills.is_empty();
    let toggle_id = SharedString::from(tool.id.clone());
    let toggle_transcript = transcript.clone();
    let summary = h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(StatusDot::new(tone))
        .when(skill_read, |summary| {
            let label = skill_summary(presentation);
            let tooltip = label.clone();
            summary.child(
                typography(
                    div()
                        .id(ElementId::Name(
                            format!("agent-tool-skill-summary-{}", tool.id).into(),
                        ))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .tooltip(move |window, cx| {
                            Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
                        }),
                    TypographyRole::Control,
                    size,
                    cx,
                )
                .child(label),
            )
        })
        .when(!skill_read, |summary| {
            let display_name = presentation
                .summary
                .clone()
                .unwrap_or_else(|| tool_display_name(&tool.name).to_string());
            let target = presentation
                .target
                .as_deref()
                .map(single_line_summary)
                .filter(|target| !target.is_empty() && target.as_str() != display_name.trim());
            let has_summary = presentation.summary.is_some();
            let has_target = target.is_some();
            let label_tooltip = display_name.clone();
            summary
                .child(
                    typography(
                        div()
                            .id(ElementId::Name(
                                format!("agent-tool-label-{}", tool.id).into(),
                            ))
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(SharedString::from(label_tooltip.clone()))
                                    .build(window, cx)
                            })
                            .when(has_summary || !has_target, |label| label.flex_1())
                            .when(!has_summary && has_target, |label| label.flex_shrink_0()),
                        TypographyRole::Control,
                        size,
                        cx,
                    )
                    .child(display_name),
                )
                .when_some(target, |summary, target| {
                    let target_tooltip = target.clone();
                    summary.child(
                        typography(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-tool-target-{}", tool.id).into(),
                                ))
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_start()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(SharedString::from(target_tooltip.clone()))
                                        .build(window, cx)
                                }),
                            TypographyRole::Metadata,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary)
                        .child(SharedString::from(target)),
                    )
                })
        })
        .child(
            typography(div().flex_shrink_0(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(status_label),
        );
    let error_key = if matches!(tool.status, app::ToolStatus::Interrupted) {
        "agent.tool.interrupted"
    } else {
        "agent.tool.error"
    };
    let asked_questions = !presentation.asked_questions.is_empty();
    let has_inline_body = presentation.error.is_some() || skill_read || asked_questions;
    let skill_cards = skill_read.then(|| {
        render_skill_cards(
            &tool.id,
            presentation,
            on_open_skill.as_ref(),
            selection,
            cx,
        )
    });
    let asked_cards = asked_questions.then(|| {
        render_asked_questions(&tool.id, presentation, selection, cx)
    });
    v_flex()
        .w_full()
        .min_w_0()
        .child(
            Disclosure::new(ElementId::Name(format!("agent-tool-{}", tool.id).into()))
                .with_size(Size::Small)
                .expanded(expanded)
                .on_change(move |_, _, cx| {
                    if let Err(error) = toggle_transcript.update(cx, |model, cx| {
                        model.toggle_tool(toggle_id.as_ref(), cx);
                    }) {
                        logging::warn!(reason = ?error, "transcript released before tool toggle");
                    }
                })
                .summary(summary),
        )
        .when_some(plugin_rewrite, |column, rewrite| {
            column.child(render_tool_rewrite(&rewrite, cx))
        })
        .when(expanded && has_inline_body, |column| {
            column.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .pt(theme.style.space.control_gap)
                    .when_some(presentation.error.clone(), |body, error| {
                        body.child(selectable_alert(
                            ElementId::Name(format!("agent-tool-error-{}", tool.id).into()),
                            SharedString::from(crate::i18n::localize_key(error_key)),
                            Some(SharedString::from(error)),
                            StatusTone::Danger,
                            None,
                            None,
                            selection,
                            cx,
                        ))
                    })
                    .when_some(skill_cards, |body, cards| body.child(cards))
                    .when_some(asked_cards, |body, cards| body.child(cards)),
            )
        })
        .into_any_element()
}

fn render_tool_rewrite(rewrite: &ToolRewriteDisplay, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let toggle_label = SharedString::from(t!("agent.plugin.tool_original_rewritten").into_owned());
    let on_toggle = rewrite.on_toggle.clone();
    let toggle_id =
        ElementId::Name(format!("agent-tool-rewrite-toggle-{}", rewrite.tool_call_id).into());
    let (view_label, text) = if rewrite.show_rewritten {
        (
            SharedString::from(t!("agent.plugin.tool_rewritten").into_owned()),
            rewrite.rewritten_text.clone(),
        )
    } else {
        (
            SharedString::from(t!("agent.plugin.tool_original").into_owned()),
            rewrite.original_text.clone(),
        )
    };
    let text = text.unwrap_or_else(|| t!("agent.plugin.tool_text_missing").into_owned());
    Surface::new()
        .variant(SurfaceVariant::Inset)
        .padding(theme.style.space.control_gap)
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            ToggleChip::new(toggle_id, toggle_label)
                                .selected(rewrite.show_rewritten)
                                .with_size(Size::Small)
                                .on_change(move |_, window, cx| (on_toggle)(window, cx)),
                        )
                        .child(
                            typography(
                                div().flex_1().min_w_0().whitespace_normal(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(
                                t!(
                                    "agent.plugin.rewritten_by",
                                    plugin = rewrite.plugin_id.as_str()
                                )
                                .into_owned(),
                            )),
                        ),
                )
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(view_label),
                )
                .child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Body,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.primary)
                    .child(SharedString::from(text)),
                ),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The chunk keeps its parent, index, content, disclosure state, transcript and selection explicit."
)]
pub(crate) fn render_tool_detail_chunk(
    parent_tool_id: &SharedString,
    chunk_ix: usize,
    content: &Arc<str>,
    show_more: bool,
    show_less: bool,
    transcript: &WeakEntity<TranscriptModel>,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let more_id = parent_tool_id.clone();
    let more_transcript = transcript.clone();
    let less_id = parent_tool_id.clone();
    let less_transcript = transcript.clone();
    let body = render_markdown_block_with_selection(
        ElementId::Name(format!("agent-tool-md-{parent_tool_id}-{chunk_ix}").into()),
        content,
        false,
        selection,
        cx,
    );
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .pl(theme.style.space.panel_padding + theme.style.space.field_detail_gap)
        .child(body)
        .when(show_more, |column| {
            column.child(
                action_button_sized(
                    ElementId::Name(format!("agent-tool-more-{parent_tool_id}").into()),
                    true,
                    Size::Small,
                    cx,
                )
                .ghost()
                .label(t!("agent.tool.show_more").into_owned())
                .on_click(move |_, _, cx| {
                    if let Err(error) = more_transcript.update(cx, |model, cx| {
                        model.show_more_tool(more_id.as_ref(), cx);
                    }) {
                        logging::warn!(reason = ?error, "transcript released before tool expand");
                    }
                }),
            )
        })
        .when(show_less, |column| {
            column.child(
                action_button_sized(
                    ElementId::Name(format!("agent-tool-less-{parent_tool_id}").into()),
                    true,
                    Size::Small,
                    cx,
                )
                .ghost()
                .label(t!("agent.tool.show_less").into_owned())
                .on_click(move |_, _, cx| {
                    if let Err(error) = less_transcript.update(cx, |model, cx| {
                        model.show_less_tool(less_id.as_ref(), cx);
                    }) {
                        logging::warn!(reason = ?error, "transcript released before tool collapse");
                    }
                }),
            )
        })
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The command card keeps its identity, command, directory, sandbox flag, output tail, total and selection explicit."
)]
pub fn render_command_output(
    id_prefix: &str,
    command: &str,
    working_directory: &str,
    unsandboxed: bool,
    tail_lines: &[SharedString],
    total_lines: usize,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let shown = visible_tail(tail_lines, COMMAND_OUTPUT_MAX_LINES);
    let body = shown
        .iter()
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let command_text = single_line_summary(command);
    let command_tooltip = command.to_owned();
    let command_clip = command.to_owned();
    let output_clip = body.clone();
    let has_output = !body.is_empty();
    let output_text = SharedString::from(body);
    surface_inset(cx)
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(concept(Concept::Terminal))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.secondary),
                )
                .child(
                    typography(
                        div()
                            .id(ElementId::Name(
                                format!("agent-command-line-{id_prefix}").into(),
                            ))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(SharedString::from(command_tooltip.clone()))
                                    .build(window, cx)
                            }),
                        TypographyRole::Code,
                        size,
                        cx,
                    )
                    .child(SharedString::from(command_text)),
                )
                .when(unsandboxed, |row| {
                    row.child(
                        Icon::new(status(StatusTone::Warning))
                            .with_size(Size::Small)
                            .text_color(theme.colors.status.warning),
                    )
                })
                .child(copy_action(
                    ElementId::Name(format!("agent-command-copy-{id_prefix}").into()),
                    move |_| command_clip.clone(),
                )),
        )
        .child(directory_row(
            format!("agent-command-directory-{id_prefix}"),
            working_directory.to_owned(),
            cx,
        ))
        .when(has_output, |card| {
            card.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("agent.tool.output").into_owned()),
                            )
                            .child(copy_action(
                                ElementId::Name(
                                    format!("agent-command-output-copy-{id_prefix}").into(),
                                ),
                                move |_| output_clip.clone(),
                            )),
                    )
                    .child(div().w_full().min_w_0().child(styled_plain_text(
                        ElementId::Name(format!("agent-command-output-text-{id_prefix}").into()),
                        output_text,
                        TypographyRole::Code,
                        theme.colors.text.primary,
                        selection,
                        cx,
                    ))),
            )
        })
        .when(total_lines > shown.len(), |card| {
            card.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(
                        t!(
                            "agent.command.more",
                            shown = shown.len(),
                            total = total_lines
                        )
                        .into_owned(),
                    ),
            )
        })
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Default)]
struct ApprovalCardMetrics {
    header: Option<Pixels>,
    body: Option<Pixels>,
    footer: Option<Pixels>,
}

fn approval_height_recorder<T: 'static>(
    state: Entity<T>,
    get: fn(&T) -> Option<Pixels>,
    set: fn(&mut T, Pixels),
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, cx| {
        let height = bounds.size.height;
        if get(&state.read(cx)) == Some(height) {
            return;
        }
        let state = state.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, _| set(state, height));
            window.refresh();
        });
    }
}

pub fn render_approval(
    approval: &app::PendingApproval,
    expired: bool,
    primary: bool,
    selection: Option<&ChatTextSelectionHandle>,
    window: &mut Window,
    cx: &mut App,
    on_action: impl Fn(ApprovalAction, &mut Window, &mut App) + 'static,
) -> AnyElement {
    render_approval_with_max_height(
        approval,
        expired,
        primary,
        selection,
        window,
        cx,
        None,
        on_action,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Approval cards keep approval state, selection, window, height bound and action handler explicit."
)]
pub fn render_approval_with_max_height(
    approval: &app::PendingApproval,
    expired: bool,
    primary: bool,
    selection: Option<&ChatTextSelectionHandle>,
    window: &mut Window,
    cx: &mut App,
    max_height: Option<Pixels>,
    on_action: impl Fn(ApprovalAction, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_action = Rc::new(on_action);
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    let warning = theme.colors.status.warning;
    let muted = theme.colors.text.muted;
    let approval_id = approval.id().clone();
    let card_metrics = window.use_keyed_state(
        ElementId::Name(format!("agent-approval-card-metrics-{approval_id}").into()),
        cx,
        |_, _| ApprovalCardMetrics::default(),
    );
    let (icon, title, detail) = match approval.request() {
        app::ApprovalRequest::AgentCommand { approval } => {
            let reason = approval.reason.clone();
            let directory = approval.working_directory.clone();
            let detail = v_flex()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(command_code_block(
                    format!("agent-approval-command-{approval_id}"),
                    &approval.command.join(" "),
                ))
                .when_some(reason, |detail, reason| {
                    detail.child(div().min_w_0().child(styled_plain_text(
                        ElementId::Name(
                            format!("agent-approval-reason-{approval_id}").into(),
                        ),
                        SharedString::from(reason),
                        TypographyRole::Body,
                        theme.colors.text.secondary,
                        selection,
                        cx,
                    )))
                })
                .child(directory_row(
                    format!("agent-approval-directory-{approval_id}"),
                    directory,
                    cx,
                ))
                .into_any_element();
            (
                Concept::Terminal,
                t!("agent.approval.command").into_owned(),
                Some(detail),
            )
        }
        app::ApprovalRequest::AgentPatch { approval } => {
            let reason = approval.reason.clone();
            let mut file_rows = Vec::with_capacity(approval.files.len());
            for (index, file) in approval.files.iter().enumerate() {
                file_rows.push(render_patch_file_row(
                    &approval_id,
                    index == 0,
                    file,
                    &theme,
                    window,
                    cx,
                ));
            }
            let detail = v_flex()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(theme.style.space.control_gap)
                        .w_full()
                        .min_w_0()
                        .child(
                            v_flex()
                                .gap(theme.style.space.control_gap)
                                .w_full()
                                .min_w_0()
                                .children(file_rows),
                        ),
                )
                .when_some(reason, |detail, reason| {
                    detail.child(div().min_w_0().child(styled_plain_text(
                        ElementId::Name(
                            format!("agent-approval-patch-reason-{approval_id}").into(),
                        ),
                        SharedString::from(reason),
                        TypographyRole::Body,
                        theme.colors.text.secondary,
                        selection,
                        cx,
                    )))
                })
                .into_any_element();
            (
                Concept::Document,
                t!("agent.approval.patch").into_owned(),
                Some(detail),
            )
        }
        app::ApprovalRequest::AgentPluginTool { approval } => {
            let summary = plugin_tool_approval_summary(approval);
            let access_tone = match approval.access {
                app::ToolAccess::ReadOnly => StatusTone::Info,
                app::ToolAccess::Mutating => StatusTone::Warning,
            };
            let detail = v_flex()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(concept(Concept::Plugins))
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
                            .text_color(theme.colors.text.primary)
                            .child(SharedString::from(summary.plugin_name.clone())),
                        )
                        .child(
                            StatusBadge::new(
                                access_tone,
                                SharedString::from(summary.access.clone()),
                            )
                            .id(ElementId::Name(
                                format!("agent-approval-plugin-access-{approval_id}").into(),
                            ))
                            .variant(StatusBadgeVariant::Soft),
                        ),
                )
                .child(
                    typography(div().min_w_0(), TypographyRole::Body, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(SharedString::from(
                            t!(
                                "agent.approval.plugin_tool.tool",
                                tool = summary.tool.as_str()
                            )
                            .into_owned(),
                        )),
                )
                .child(
                    typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                        .text_color(muted)
                        .child(SharedString::from(
                            t!(
                                "agent.approval.plugin_tool.source",
                                plugin_id = summary.plugin_id.as_str()
                            )
                            .into_owned(),
                        )),
                )
                .child(command_code_block(
                    format!("agent-approval-plugin-arguments-{approval_id}"),
                    &summary.arguments_preview,
                ))
                .into_any_element();
            (
                Concept::Plugins,
                t!("agent.approval.plugin_tool").into_owned(),
                Some(detail),
            )
        }
        _ => (
            Concept::Logs,
            t!("agent.approval.generic").into_owned(),
            None,
        ),
    };
    let action = {
        let on_action = on_action.clone();
        move |action: ApprovalAction| {
            let on_action = on_action.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                on_action(action, window, cx);
            }
        }
    };
    let deny = action(ApprovalAction::Decide(app::ApprovalDecision::Deny));
    let abort = action(ApprovalAction::Decide(app::ApprovalDecision::Abort));
    let approve = action(ApprovalAction::Decide(app::ApprovalDecision::Approve));
    let allow_all = action(ApprovalAction::AllowAllSandboxed);
    let unsandboxed = matches!(
        approval.request(),
        app::ApprovalRequest::AgentCommand { approval } if approval.unsandboxed
    );
    let allow_all_available = allow_all_sandboxed_available(approval.request()) && !expired;
    let id = &approval_id;
    let header = h_flex()
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .w_full()
        .min_w_0()
        .child(
            Icon::new(concept(icon))
                .with_size(Size::Small)
                .text_color(warning),
        )
        .child(
            typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                .truncate()
                .child(SharedString::from(title)),
        )
        .when(unsandboxed, |row| {
            row.child(
                StatusBadge::new(
                    StatusTone::Warning,
                    t!("agent.approval.unsandboxed").into_owned(),
                )
                .variant(StatusBadgeVariant::Soft),
            )
        })
        .on_prepaint(approval_height_recorder(
            card_metrics.clone(),
            |metrics| metrics.header,
            |metrics, height| metrics.header = Some(height),
        ));
    let footer = v_flex()
        .flex_shrink_0()
        .gap(theme.style.space.field_detail_gap)
        .w_full()
        .min_w_0()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .w_full()
                .flex_wrap()
                .child(
                    action_button(format!("agent-approval-abort-{id}"), !expired, cx)
                        .ghost()
                        .label(t!("agent.approval.abort").into_owned())
                        .tooltip(t!("agent.approval.abort_hint").into_owned())
                        .on_click(abort),
                )
                .child(div().flex_1())
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .justify_end()
                        .child(
                            action_button(
                                format!("agent-approval-reject-{id}"),
                                !expired,
                                cx,
                            )
                            .ghost()
                            .label(t!("agent.approval.deny").into_owned())
                            .on_click(deny),
                        )
                        .when(allow_all_available, |row| {
                            row.child(
                                action_button(
                                    format!("agent-approval-allow-all-{id}"),
                                    true,
                                    cx,
                                )
                                .label(t!("agent.approval.allow_all").into_owned())
                                .on_click(allow_all),
                            )
                        })
                        .child(
                            action_button(
                                format!("agent-approval-approve-{id}"),
                                !expired,
                                cx,
                            )
                            .when(primary, |button| button.primary())
                            .label(t!("agent.approval.approve").into_owned())
                            .on_click(approve),
                        ),
                ),
        )
        .when(expired, |footer| {
            footer.child(div().min_w_0().child(styled_plain_text(
                ElementId::Name(format!("agent-approval-expired-{id}").into()),
                SharedString::from(t!("agent.approval.expired").into_owned()),
                TypographyRole::Caption,
                muted,
                selection,
                cx,
            )))
        })
        .on_prepaint(approval_height_recorder(
            card_metrics.clone(),
            |metrics| metrics.footer,
            |metrics, height| metrics.footer = Some(height),
        ));
    let has_detail = detail.is_some();
    let detail = detail.map(|detail| {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(detail)
            .on_prepaint(approval_height_recorder(
                card_metrics.clone(),
                |metrics| metrics.body,
                |metrics, height| metrics.body = Some(height),
            ))
            .into_any_element()
    });
    let measured = *card_metrics.read(cx);
    let body_height = if has_detail {
        measured.body
    } else {
        Some(Pixels::ZERO)
    };
    let natural_height = match (measured.header, body_height, measured.footer) {
        (Some(header), Some(body), Some(footer)) => {
            let children = if has_detail { 3. } else { 2. };
            let detail_edge = if has_detail {
                theme.style.border.divider_width
            } else {
                Pixels::ZERO
            };
            Some(
                header
                    + body
                    + footer
                    + detail_edge
                    + theme.style.border.width * 2.
                    + theme.style.space.panel_padding * 2.
                    + theme.style.space.control_gap * (children - 1.),
            )
        }
        _ => None,
    };
    let card_height = match (max_height, natural_height) {
        (Some(max_height), Some(natural)) => Some(natural.min(max_height)),
        (Some(max_height), None) => Some(max_height),
        (None, Some(natural)) => Some(natural),
        (None, None) => None,
    };
    let mut card = Surface::new()
        .variant(SurfaceVariant::Raised)
        .flex_shrink_0()
        .min_h_0()
        .padding(theme.style.space.panel_padding)
        .gap(theme.style.space.control_gap)
        .w_full()
        .min_w_0()
        .child(header);
    if let Some(height) = card_height {
        card = card.h(height);
    }
    if let Some(max_height) = max_height {
        card = card.max_h(max_height);
    }
    if let Some(detail) = detail {
        let scroll_id = format!("agent-approval-body-scroll-{id}");
        let scroll = persistent_scroll_handle(
            ElementId::from(format!("{scroll_id}-scroll-handle")),
            window,
            cx,
        );
        card = card.child(
            div()
                .relative()
                .w_full()
                .min_w_0()
                .flex_auto()
                .min_h_0()
                .child(
                    ScrollRegion::new(scroll_id.clone())
                        .scroll_handle(scroll.clone())
                        .header_edge(true)
                        .footer_edge(true)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .pr(Scrollbar::width())
                                .child(detail),
                        ),
                )
                .child(
                    Scrollbar::vertical(&scroll)
                        .id(ElementId::from(format!("{scroll_id}-bar")))
                        .mode(ScrollbarMode::Always),
                ),
        );
    }
    card.child(footer).into_any_element()
}

const APPROVAL_DIFF_PREVIEW_LINES: usize = 20;

#[derive(Clone, Copy)]
struct PatchFileDisclosureState {
    expanded: bool,
    show_all: bool,
}

fn patch_change_badge(
    approval_id: &app::ApprovalId,
    path: &str,
    change: app::PatchFileChange,
) -> StatusBadge {
    let (tone, label) = match change {
        app::PatchFileChange::Added => {
            (StatusTone::Success, t!("agent.tool.added").into_owned())
        }
        app::PatchFileChange::Updated => {
            (StatusTone::Info, t!("agent.tool.updated").into_owned())
        }
        app::PatchFileChange::Deleted => {
            (StatusTone::Danger, t!("agent.tool.deleted").into_owned())
        }
        app::PatchFileChange::Moved => {
            (StatusTone::Neutral, t!("agent.tool.moved").into_owned())
        }
    };
    StatusBadge::new(tone, label)
        .id(ElementId::Name(
            format!("agent-approval-patch-badge-{approval_id}-{path}").into(),
        ))
        .variant(StatusBadgeVariant::Soft)
}

fn patch_full_path(file: &app::PatchFileView) -> String {
    match file.change {
        app::PatchFileChange::Moved => match file.moved_from.as_deref() {
            Some(from) => format!("{from} → {}", file.path),
            None => file.path.clone(),
        },
        app::PatchFileChange::Added
        | app::PatchFileChange::Updated
        | app::PatchFileChange::Deleted => file.path.clone(),
    }
}

fn truncated_file_name(
    file_name: &str,
    max_width: Pixels,
    measure: &impl Fn(&str) -> Pixels,
) -> String {
    if measure(file_name) <= max_width {
        return file_name.to_owned();
    }
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            (stem, format!(".{extension}"))
        }
        _ => (file_name, String::new()),
    };
    let stem_chars = stem.chars().collect::<Vec<_>>();
    let total = stem_chars.len();
    for kept in (0..total).rev() {
        let front = kept.div_ceil(2);
        let back = kept - front;
        let front_text = stem_chars.iter().take(front).collect::<String>();
        let back_text = stem_chars.iter().skip(total - back).collect::<String>();
        let candidate = format!("{front_text}…{back_text}{extension}");
        if measure(&candidate) <= max_width {
            return candidate;
        }
    }
    if measure(&extension) <= max_width {
        return extension;
    }
    "…".to_owned()
}

fn truncated_patch_path(
    path: &str,
    max_width: Pixels,
    measure: &impl Fn(&str) -> Pixels,
) -> String {
    if measure(path) <= max_width {
        return path.to_owned();
    }
    let segments = path.split('/').collect::<Vec<_>>();
    let Some((file_name, directories)) = segments.split_last() else {
        return path.to_owned();
    };
    if directories.is_empty() {
        return truncated_file_name(file_name, max_width, measure);
    }
    let directory_count = directories.len();
    let mut best: Option<(Pixels, String)> = None;
    for head in 0..=directory_count {
        for tail in 0..=directory_count {
            if head + tail >= directory_count {
                continue;
            }
            let candidate = if head == 0 && tail == 0 {
                format!("…/{file_name}")
            } else if tail == 0 {
                format!("{}/…/{file_name}", directories[..head].join("/"))
            } else if head == 0 {
                format!(
                    "…/{}/{}",
                    directories[directory_count - tail..].join("/"),
                    file_name
                )
            } else {
                format!(
                    "{}/…/{}/{}",
                    directories[..head].join("/"),
                    directories[directory_count - tail..].join("/"),
                    file_name
                )
            };
            let width = measure(&candidate);
            if width <= max_width
                && best
                    .as_ref()
                    .map_or(true, |(best_width, _)| width > *best_width)
            {
                best = Some((width, candidate));
            }
        }
    }
    if let Some((_, candidate)) = best {
        return candidate;
    }
    truncated_file_name(file_name, max_width, measure)
}

fn patch_path_label(path: &str, size: Size, cx: &App, fill: bool) -> impl IntoElement {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.typography(TypographyRole::Code, size);
    let font_size = scaled(metrics.size, cx);
    let line_height = scaled(metrics.line_height, cx);
    let font = Font {
        weight: metrics.weight,
        ..font(metrics.family)
    };
    let color = theme.colors.text.primary;
    let path = path.to_owned();
    let label = canvas(
        move |bounds, window, _cx| {
            let measured = |text: &str| {
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color,
                    ..Default::default()
                };
                window
                    .text_system()
                    .shape_line(SharedString::from(text.to_owned()), font_size, &[run], None)
                    .width()
            };
            let display = truncated_patch_path(&path, bounds.size.width, &measured);
            let run = TextRun {
                len: display.len(),
                font,
                color,
                ..Default::default()
            };
            window.text_system().shape_line(
                SharedString::from(display),
                font_size,
                &[run],
                None,
            )
        },
        move |bounds, line, window, cx| {
            if let Err(error) = line.paint(
                bounds.origin,
                line_height,
                TextAlign::Left,
                Some(bounds.size.width),
                window,
                cx,
            ) {
                logging::warn!(reason = ?error, "patch approval path paint skipped");
            }
        },
    );
    label
        .h(line_height)
        .min_w_0()
        .when(fill, |label| label.w_full())
        .when(!fill, |label| label.flex_1())
}

fn patch_content_line_count(file: &app::PatchFileView) -> usize {
    file.diff
        .iter()
        .filter(|line| line.kind != app::PatchDiffLineKind::Gap)
        .count()
}

fn approval_diff_lines(file: &app::PatchFileView, limit: Option<usize>) -> Vec<DiffLine> {
    let mut remaining = limit.unwrap_or(usize::MAX);
    let mut lines = Vec::new();
    for line in &file.diff {
        if remaining == 0 {
            break;
        }
        match line.kind {
            app::PatchDiffLineKind::Context => {
                remaining = remaining.saturating_sub(1);
                lines.push(DiffLine::new(
                    DiffLineTone::Context,
                    line.line,
                    line.text.clone(),
                    0,
                ));
            }
            app::PatchDiffLineKind::Added => {
                remaining = remaining.saturating_sub(1);
                lines.push(DiffLine::new(
                    DiffLineTone::Added,
                    line.line,
                    line.text.clone(),
                    0,
                ));
            }
            app::PatchDiffLineKind::Removed => {
                remaining = remaining.saturating_sub(1);
                lines.push(DiffLine::new(
                    DiffLineTone::Removed,
                    line.line,
                    line.text.clone(),
                    0,
                ));
            }
            app::PatchDiffLineKind::Gap => lines.push(DiffLine::gap(line.skipped)),
        }
    }
    lines
}

fn render_patch_file_row(
    approval_id: &app::ApprovalId,
    first: bool,
    file: &app::PatchFileView,
    theme: &AppTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let size = theme.style.default_size;
    let expandable = file.binary || !file.diff.is_empty();
    let full_path = patch_full_path(file);
    let path_content = match file.change {
        app::PatchFileChange::Moved => match file.moved_from.as_deref() {
            Some(from) => h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.field_detail_gap)
                .child(patch_path_label(from, size, cx, false))
                .child(
                    typography(div().flex_shrink_0(), TypographyRole::Code, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from("→")),
                )
                .child(patch_path_label(&file.path, size, cx, false))
                .into_any_element(),
            None => patch_path_label(&file.path, size, cx, true).into_any_element(),
        },
        app::PatchFileChange::Added
        | app::PatchFileChange::Updated
        | app::PatchFileChange::Deleted => {
            patch_path_label(&file.path, size, cx, true).into_any_element()
        }
    };
    let summary = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(patch_change_badge(approval_id, &file.path, file.change))
        .child(
            div()
                .id(ElementId::Name(
                    format!("agent-approval-patch-path-{approval_id}-{}", file.path).into(),
                ))
                .flex_1()
                .min_w_0()
                .tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx))
                .child(path_content),
        )
        .child(
            h_flex()
                .gap_1()
                .flex_shrink_0()
                .child(
                    typography(div(), TypographyRole::Metadata, size, cx)
                        .text_color(theme.colors.status.success)
                        .child(SharedString::from(format!(
                            "+{}",
                            crate::format::integer(file.additions as i64)
                        ))),
                )
                .child(
                    typography(div(), TypographyRole::Metadata, size, cx)
                        .text_color(theme.colors.status.danger)
                        .child(SharedString::from(format!(
                            "−{}",
                            crate::format::integer(file.deletions as i64)
                        ))),
                ),
        );
    if !expandable {
        return summary.into_any_element();
    }
    let file_key = format!("agent-approval-patch-file-{approval_id}-{}", file.path);
    let state_key = ElementId::Name(
        format!("agent-approval-patch-file-state-{approval_id}-{}", file.path).into(),
    );
    let state = window.use_keyed_state(state_key, cx, |_, _| PatchFileDisclosureState {
        expanded: first,
        show_all: false,
    });
    let (expanded, show_all) = {
        let state = state.read(cx);
        (state.expanded, state.show_all)
    };
    let toggle_state = state.clone();
    let total_lines = patch_content_line_count(file);
    let limited = !show_all && total_lines > APPROVAL_DIFF_PREVIEW_LINES;
    let diff_id = ElementId::NamedChild(
        Arc::new(ElementId::Name(file_key.clone().into())),
        "diff".into(),
    );
    let diff = DiffView::new(
        diff_id,
        approval_diff_lines(file, limited.then_some(APPROVAL_DIFF_PREVIEW_LINES)),
    )
    .with_size(size)
    .omitted_lines(file.omitted_lines)
    .binary(file.binary);
    let more_state = state.clone();
    let more = action_button_sized(
        ElementId::Name(
            format!("agent-approval-patch-more-{approval_id}-{}", file.path).into(),
        ),
        true,
        Size::Small,
        cx,
    )
    .ghost()
    .label(
        t!(
            "agent.approval.patch.show_all_lines",
            count = crate::format::integer(total_lines as i64)
        )
        .into_owned(),
    )
    .on_click(move |_, _, cx| {
        more_state.update(cx, |state, cx| {
            state.show_all = true;
            cx.notify();
        });
    });
    let less_state = state.clone();
    let less = action_button_sized(
        ElementId::Name(
            format!("agent-approval-patch-less-{approval_id}-{}", file.path).into(),
        ),
        true,
        Size::Small,
        cx,
    )
    .ghost()
    .label(t!("agent.tool.show_less").into_owned())
    .on_click(move |_, _, cx| {
        less_state.update(cx, |state, cx| {
            state.show_all = false;
            cx.notify();
        });
    });
    let body = v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .pt(theme.style.space.control_gap)
        .child(diff)
        .when(total_lines > APPROVAL_DIFF_PREVIEW_LINES && show_all, |body| {
            body.child(less)
        })
        .when(
            total_lines > APPROVAL_DIFF_PREVIEW_LINES && !show_all,
            |body| body.child(more),
        );
    Disclosure::new(ElementId::Name(file_key.into()))
        .with_size(size)
        .expanded(expanded)
        .summary(div().flex_1().min_w_0().child(summary))
        .on_change(move |expanded: &bool, _, cx| {
            let expanded = *expanded;
            toggle_state.update(cx, |state, cx| {
                state.expanded = expanded;
                cx.notify();
            });
        })
        .child(body)
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalAction {
    Decide(app::ApprovalDecision),
    AllowAllSandboxed,
}

fn allow_all_sandboxed_available(request: &app::ApprovalRequest) -> bool {
    match request {
        app::ApprovalRequest::AgentCommand { approval } => !approval.unsandboxed,
        _ => false,
    }
}

fn command_text_view_style(cx: &App) -> TextViewStyle {
    let theme = cx.global::<AppTheme>();
    TextViewStyle::default().code_block(
        StyleRefinement::default()
            .border_0()
            .p(Pixels::ZERO)
            .bg(theme.transparent()),
    )
}

fn fenced_markdown(text: &str) -> String {
    let fence = fence_for(text);
    format!("{fence}\n{text}\n{fence}")
}

fn command_code_block(id: impl Into<ElementId>, command: &str) -> CommandCodeBlock {
    CommandCodeBlock::new(id, command)
}

#[derive(IntoElement)]
struct CommandCodeBlock {
    id: ElementId,
    command: SharedString,
}

impl CommandCodeBlock {
    fn new(id: impl Into<ElementId>, command: &str) -> Self {
        Self {
            id: id.into(),
            command: SharedString::from(command),
        }
    }
}

impl RenderOnce for CommandCodeBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = persistent_scroll_handle(
            ElementId::NamedChild(Arc::new(self.id.clone()), "scroll-handle".into()),
            window,
            cx,
        );
        let theme = cx.global::<AppTheme>();
        Surface::new()
            .variant(SurfaceVariant::Inset)
            .padding(theme.style.space.control_gap)
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id(ElementId::NamedChild(
                        Arc::new(self.id.clone()),
                        "scroll".into(),
                    ))
                    .w_full()
                    .min_w_0()
                    .max_h(theme.style.space.panel_padding * 8.)
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_scroll({
                        let scroll = scroll.clone();
                        move |event, window, cx| contain_vertical_scroll(&scroll, event, window, cx)
                    })
                    .child(
                        TextView::markdown(self.id, fenced_markdown(&self.command))
                            .selectable(true)
                            .style(command_text_view_style(cx))
                            .w_full()
                            .min_w_0(),
                    ),
            )
    }
}

const APPROVAL_PATH_MAX_CHARS: usize = 64;

fn shortened_path(path: &str) -> String {
    let characters = path.chars().count();
    if characters <= APPROVAL_PATH_MAX_CHARS {
        return path.to_owned();
    }
    let head_length = (APPROVAL_PATH_MAX_CHARS - 3) / 3;
    let tail_length = APPROVAL_PATH_MAX_CHARS - 1 - head_length;
    let head: String = path.chars().take(head_length).collect();
    let tail: String = path
        .chars()
        .rev()
        .take(tail_length)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

fn directory_row(id: impl Into<ElementId>, path: String, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let display = t!(
        "agent.command.directory",
        path = shortened_path(&path)
    )
    .into_owned();
    let tooltip_path = path.clone();
    h_flex()
        .id(id)
        .gap_1()
        .items_center()
        .min_w_0()
        .w_full()
        .child(
            Icon::new(concept(Concept::Folder))
                .with_size(Size::Small)
                .text_color(theme.colors.text.muted),
        )
        .child(
            typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                .truncate()
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(display)),
        )
        .tooltip(move |window, cx| Tooltip::new(tooltip_path.clone()).build(window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::{SharedString, px};

    use super::{
        APPROVAL_PATH_MAX_CHARS, COMMAND_OUTPUT_MAX_LINES, MESSAGE_IMAGE_MAX_HEIGHT,
        MESSAGE_IMAGE_MAX_WIDTH, allow_all_sandboxed_available, approval_diff_lines,
        attachment_asset_type, fenced_markdown, fitted_frame, patch_content_line_count,
        plugin_context_is_long, plugin_tool_approval_summary, shortened_path, skill_summary,
        truncated_patch_path, user_message_copy_payload, visible_tail,
    };
    use crate::agent::tool_details::{SkillRead, ToolPresentation};

    fn skill(name: &str, display_name: &str) -> SkillRead {
        SkillRead {
            name: name.to_owned(),
            display_name: Some(display_name.to_owned()),
            description: Some("description".to_owned()),
            location: Some(".agents/skills/x/SKILL.md".to_owned()),
        }
    }

    #[test]
    fn skill_summaries_name_one_skill_or_count_the_overflow() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let single = ToolPresentation {
            summary: None,
            target: None,
            files: Vec::new(),
            exit_status: None,
            sections: Vec::new(),
            skills: vec![skill("workflow", "Video production workflow")],
            skill_reference: None,
            asked_questions: Vec::new(),
            error: None,
        };
        assert_eq!(
            skill_summary(&single).as_ref(),
            "Read skill · Video production workflow"
        );
        let mut reference = single.clone();
        reference.skill_reference = Some("references/nodes.md".to_owned());
        assert_eq!(
            skill_summary(&reference).as_ref(),
            "Read skill reference · Video production workflow / references/nodes.md"
        );
        let batched = ToolPresentation {
            skills: ["a", "b", "c", "d", "e"]
                .into_iter()
                .map(|name| skill(name, name))
                .collect(),
            ..single
        };
        assert_eq!(skill_summary(&batched).as_ref(), "Read skills · a, b, c +2");
    }

    #[test]
    fn user_message_copy_payload_keeps_the_raw_reference_syntax() {
        let view = app::UserMessageView {
            id: "user-1".to_owned(),
            queue_id: None,
            content: "见 @{linxiao}".to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        assert_eq!(user_message_copy_payload(&view).as_ref(), "见 @{linxiao}");
    }

    #[test]
    fn message_images_keep_their_ratio_within_the_frame_bounds() {
        for ((width, height), expected) in [
            ((1920u32, 1080u32), (320., 180.)),
            ((400, 800), (120., 240.)),
            ((64, 64), (64., 64.)),
        ] {
            let (fitted_width, fitted_height) = fitted_frame(width, height);
            assert!(
                (fitted_width - expected.0).abs() < 0.001,
                "{width}x{height}"
            );
            assert!(
                (fitted_height - expected.1).abs() < 0.001,
                "{width}x{height}"
            );
        }
        for (width, height) in [(3, 7), (5000, 3000), (1, 1), (0, 0)] {
            let (fitted_width, fitted_height) = fitted_frame(width, height);
            assert!(fitted_width <= MESSAGE_IMAGE_MAX_WIDTH);
            assert!(fitted_height <= MESSAGE_IMAGE_MAX_HEIGHT);
        }
    }

    #[test]
    fn attachment_types_follow_the_mime_prefix() {
        for (mime, expected) in [
            ("image/png", app::AssetType::Image),
            ("video/mp4", app::AssetType::Video),
            ("audio/wav", app::AssetType::Audio),
            ("text/markdown", app::AssetType::Document),
            ("application/json", app::AssetType::Document),
            ("application/pdf", app::AssetType::Other),
        ] {
            assert_eq!(attachment_asset_type(mime), expected, "{mime}");
        }
    }

    #[test]
    fn tool_names_fall_back_to_the_api_name_without_a_locale_entry() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            super::tool_display_name("read_skill").as_ref(),
            "Read skill"
        );
        assert_eq!(
            super::tool_display_name("custom_tool").as_ref(),
            "custom_tool"
        );
    }

    #[test]
    fn command_output_keeps_the_last_two_hundred_lines() {
        let lines = (0..250)
            .map(|index| SharedString::from(format!("line {index}")))
            .collect::<Vec<_>>();
        let shown = visible_tail(&lines, COMMAND_OUTPUT_MAX_LINES);
        assert_eq!(shown.len(), COMMAND_OUTPUT_MAX_LINES);
        assert_eq!(
            shown.first().map(|line| line.to_string()),
            Some("line 50".to_string())
        );
        assert_eq!(
            shown.last().map(|line| line.to_string()),
            Some("line 249".to_string())
        );
    }

    #[test]
    fn allow_all_appears_only_for_sandboxed_commands() {
        let sandboxed = app::ApprovalRequest::AgentCommand {
            approval: app::CommandApproval::new("call", vec!["make".to_owned()], "/tmp/project"),
        };
        let unsandboxed = app::ApprovalRequest::AgentCommand {
            approval: app::CommandApproval::new("call", vec!["make".to_owned()], "/tmp/project")
                .with_unsandboxed(true),
        };
        let patch = app::ApprovalRequest::AgentPatch {
            approval: app::PatchApproval::new("call", Vec::new()),
        };
        assert!(allow_all_sandboxed_available(&sandboxed));
        assert!(!allow_all_sandboxed_available(&unsandboxed));
        assert!(!allow_all_sandboxed_available(&patch));
    }

    #[test]
    fn command_fence_outgrows_backtick_runs() {
        assert_eq!(fenced_markdown("ls -la"), "```\nls -la\n```");
        let command = "printf '```'";
        let fenced = fenced_markdown(command);
        assert!(fenced.starts_with("````\n"));
        assert!(fenced.ends_with("\n````"));
    }

    #[test]
    fn thinking_labels_adapt_to_duration_and_locale() {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(super::thinking_label(None, true), "Thinking…");
        assert_eq!(
            super::thinking_label(Some(Duration::from_millis(350)), true),
            "Thinking…"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(12)), true),
            "Thinking for 12 s"
        );
        assert_eq!(super::thinking_label(None, false), "Thought");
        assert_eq!(
            super::thinking_label(Some(Duration::from_millis(350)), false),
            "Thought for 350 ms"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(12)), false),
            "Thought for 12 s"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(125)), false),
            "Thought for 2m 5s"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(3725)), false),
            "Thought for 1h 2m 5s"
        );
        drop(english);

        let chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(super::thinking_label(None, true), "正在思考…");
        assert_eq!(
            super::thinking_label(Some(Duration::from_millis(350)), true),
            "正在思考…"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(12)), true),
            "正在思考 12 秒"
        );
        assert_eq!(super::thinking_label(None, false), "已思考");
        assert_eq!(
            super::thinking_label(Some(Duration::from_millis(350)), false),
            "已思考 350 毫秒"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(12)), false),
            "已思考 12 秒"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(125)), false),
            "已思考 2 分 5 秒"
        );
        assert_eq!(
            super::thinking_label(Some(Duration::from_secs(3725)), false),
            "已思考 1 小时 2 分 5 秒"
        );
        drop(chinese);
    }

    #[test]
    fn long_paths_shorten_in_the_middle() {
        let path = "/Users/someone/Documents/Openflow/projects/a-very-long-project-name/canvas";
        let shortened = shortened_path(path);
        assert_eq!(shortened.chars().count(), APPROVAL_PATH_MAX_CHARS);
        assert!(shortened.contains('…'));
        assert!(shortened.starts_with("/Users/"));
        assert!(shortened.ends_with("/canvas"));
        assert_eq!(shortened_path("/tmp/a"), "/tmp/a");
    }

    #[test]
    fn patch_paths_keep_file_names_and_elide_directories_first() {
        let measure = |text: &str| px(text.chars().count() as f32 * 10.);
        assert_eq!(
            truncated_patch_path("nodes/shot.xml", px(140.), &measure),
            "nodes/shot.xml"
        );
        assert_eq!(
            truncated_patch_path("nodes/shot.xml", px(110.), &measure),
            "…/shot.xml"
        );
        assert_eq!(
            truncated_patch_path("media/imports/linxiao-portrait.png", px(300.), &measure),
            "…/imports/linxiao-portrait.png"
        );
        let narrowed = truncated_patch_path(
            "nodes/a-very-long-file-name-for-a-portrait.png",
            px(180.),
            &measure,
        );
        assert!(narrowed.ends_with(".png"));
        assert!(narrowed.contains('…'));
        assert!(narrowed.chars().count() <= 18);
    }

    #[test]
    fn patch_preview_limit_counts_content_lines_not_gap_rows() {
        let mut file = app::PatchFileView::new("docs/script.md", 1, 1);
        file.diff = vec![
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(1),
                text: "one".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Gap,
                line: None,
                text: String::new(),
                skipped: 5,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(2),
                text: "two".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Gap,
                line: None,
                text: String::new(),
                skipped: 6,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Removed,
                line: Some(3),
                text: "three".to_owned(),
                skipped: 0,
            },
        ];
        assert_eq!(patch_content_line_count(&file), 3);
        assert_eq!(approval_diff_lines(&file, Some(2)).len(), 3);
        assert_eq!(approval_diff_lines(&file, None).len(), 5);
    }

    #[test]
    fn plugin_tool_approval_summary_carries_plugin_tool_access_arguments_and_source() {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let approval = app::PluginToolApproval::new(
            "call-1",
            "example.assistant",
            "Prompt Kit",
            "update_notes",
            "{\n  \"scene\": \"inn\"\n}",
            app::ToolAccess::Mutating,
        );
        let summary = plugin_tool_approval_summary(&approval);
        assert_eq!(summary.plugin_name, "Prompt Kit");
        assert_eq!(summary.plugin_id, "example.assistant");
        assert_eq!(summary.tool, "update_notes");
        assert_eq!(summary.access, "Write");
        assert!(summary.arguments_preview.contains("\"scene\""));
        let read = app::PluginToolApproval::new(
            "call-2",
            "example.assistant",
            "Prompt Kit",
            "lookup",
            "   ",
            app::ToolAccess::ReadOnly,
        );
        let read_summary = plugin_tool_approval_summary(&read);
        assert_eq!(read_summary.access, "Read");
        assert_eq!(read_summary.arguments_preview, "{}");
        drop(_english);
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let chinese = plugin_tool_approval_summary(&approval);
        assert_eq!(chinese.access, "写入");
    }

    #[test]
    fn plugin_context_is_long_for_long_text_or_many_lines() {
        assert!(!plugin_context_is_long("short context"));
        assert!(!plugin_context_is_long("line one\nline two\nline three\nline four"));
        assert!(plugin_context_is_long(&"长".repeat(281)));
        assert!(plugin_context_is_long("one\ntwo\nthree\nfour\nfive"));
    }
}
