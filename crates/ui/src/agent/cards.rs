use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;

pub const TOOL_JSON_LIMIT_BYTES: usize = 4 * 1024;
pub const COMMAND_OUTPUT_MAX_LINES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonToken {
    Key,
    String,
    Number,
    Keyword,
}

pub fn pretty_json(value: &serde_json::Value, limit: usize) -> (String, bool) {
    let mut text = match serde_json::to_string_pretty(value) {
        Ok(text) => text,
        Err(error) => {
            logging::warn!(reason = %error, "tool arguments could not be pretty-printed");
            value.to_string()
        }
    };
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

pub fn json_highlights(text: &str) -> Vec<(Range<usize>, JsonToken)> {
    let bytes = text.as_bytes();
    let mut highlights = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'"' {
            let start = index;
            index += 1;
            while index < bytes.len() {
                match bytes[index] {
                    b'\\' => index += 2,
                    b'"' => {
                        index += 1;
                        break;
                    }
                    _ => index += 1,
                }
            }
            let end = index.min(bytes.len());
            let mut lookahead = end;
            while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                lookahead += 1;
            }
            let token = if lookahead < bytes.len() && bytes[lookahead] == b':' {
                JsonToken::Key
            } else {
                JsonToken::String
            };
            highlights.push((start..end, token));
            continue;
        }
        if byte == b'-' || byte.is_ascii_digit() {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_digit()
                    || matches!(bytes[index], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                index += 1;
            }
            highlights.push((start..index, JsonToken::Number));
            continue;
        }
        if bytes[index..].starts_with(b"true") {
            highlights.push((index..index + 4, JsonToken::Keyword));
            index += 4;
            continue;
        }
        if bytes[index..].starts_with(b"false") {
            highlights.push((index..index + 5, JsonToken::Keyword));
            index += 5;
            continue;
        }
        if bytes[index..].starts_with(b"null") {
            highlights.push((index..index + 4, JsonToken::Keyword));
            index += 4;
            continue;
        }
        index += 1;
    }
    highlights
}

pub fn visible_tail<T>(lines: &[T], limit: usize) -> &[T] {
    let start = lines.len().saturating_sub(limit);
    &lines[start..]
}

fn mono_text_style(cx: &App) -> TextStyle {
    let theme = cx.theme();
    TextStyle {
        color: theme.foreground,
        font_family: theme.mono_font_family.clone(),
        font_size: theme.mono_font_size.into(),
        ..Default::default()
    }
}

fn highlighted_text(
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    style: &TextStyle,
) -> impl IntoElement {
    div()
        .w_full()
        .child(StyledText::new(text).with_default_highlights(style, highlights))
}

pub fn render_user_message(view: &app::UserMessageView, cx: &mut App) -> AnyElement {
    let content = view.content.clone();
    let copy_label = SharedString::from(t!("agent.message.copy").into_owned());
    h_flex()
        .w_full()
        .justify_end()
        .child(
            v_flex()
                .max_w(relative(0.85))
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .child(Label::new(SharedString::from(view.content.clone())).text_sm())
                .child(
                    h_flex().justify_end().child(
                        Button::new(SharedString::from(format!("agent-copy-{}", view.id)))
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::Copy))
                            .tooltip(copy_label.clone())
                            .accessibility_label(copy_label)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(content.clone()));
                            }),
                    ),
                ),
        )
        .into_any_element()
}

pub fn render_tool_call(tool: &app::ToolCallView, expanded: bool, cx: &mut App) -> AnyElement {
    let (icon, status_label) = match tool.status {
        app::ToolStatus::Running => (
            IconName::LoaderCircle,
            t!("agent.tool.running").into_owned(),
        ),
        app::ToolStatus::Success => (IconName::CircleCheck, t!("agent.tool.success").into_owned()),
        app::ToolStatus::Error => (IconName::CircleAlert, t!("agent.tool.error").into_owned()),
        app::ToolStatus::Interrupted => (IconName::Ban, t!("agent.tool.interrupted").into_owned()),
    };
    let (json, truncated) = pretty_json(&tool.arguments, TOOL_JSON_LIMIT_BYTES);
    let style = mono_text_style(cx);
    let theme = cx.theme();
    let highlights = json_highlights(&json)
        .into_iter()
        .map(|(range, token)| {
            let color = match token {
                JsonToken::Key => theme.info,
                JsonToken::String => theme.success,
                JsonToken::Number => theme.warning,
                JsonToken::Keyword => theme.danger,
            };
            (
                range,
                HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            )
        })
        .collect::<Vec<_>>();
    v_flex()
        .gap_1()
        .p_2()
        .rounded(theme.radius)
        .bg(theme.secondary)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
                .child(Label::new(SharedString::from(tool.name.clone())).text_xs())
                .child(
                    Label::new(SharedString::from(status_label))
                        .text_xs()
                        .text_color(theme.muted_foreground),
                ),
        )
        .child(highlighted_text(json, highlights, &style))
        .when(truncated, |card| {
            card.child(
                Label::new(t!("agent.tool.truncated").into_owned())
                    .text_xs()
                    .text_color(theme.muted_foreground),
            )
        })
        .when(expanded, |card| {
            card.when_some(tool.result.as_ref(), |card, result| {
                card.child(
                    v_flex()
                        .gap_1()
                        .child(
                            Label::new(t!("agent.tool.result").into_owned())
                                .text_xs()
                                .text_color(theme.muted_foreground),
                        )
                        .child(highlighted_text(result.clone(), Vec::new(), &style)),
                )
            })
        })
        .into_any_element()
}

pub fn render_command_output(
    command: &str,
    working_directory: &str,
    unsandboxed: bool,
    tail_lines: &[SharedString],
    total_lines: usize,
    cx: &mut App,
) -> AnyElement {
    let shown = visible_tail(tail_lines, COMMAND_OUTPUT_MAX_LINES);
    let body = shown
        .iter()
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let style = mono_text_style(cx);
    let theme = cx.theme();
    v_flex()
        .gap_1()
        .p_2()
        .rounded(theme.radius)
        .bg(theme.secondary)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(IconName::SquareTerminal)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
                .child(Label::new(SharedString::from(command.to_owned())).text_xs())
                .when(unsandboxed, |row| {
                    row.child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(theme.warning),
                    )
                }),
        )
        .child(
            Label::new(SharedString::from(working_directory.to_owned()))
                .text_xs()
                .text_color(theme.muted_foreground),
        )
        .when(!body.is_empty(), |card| {
            card.child(highlighted_text(body, Vec::new(), &style))
        })
        .when(total_lines > shown.len(), |card| {
            card.child(
                Label::new(
                    t!(
                        "agent.command.more",
                        shown = shown.len(),
                        total = total_lines
                    )
                    .into_owned(),
                )
                .text_xs()
                .text_color(theme.muted_foreground),
            )
        })
        .into_any_element()
}

pub fn render_approval(
    approval: &app::PendingApproval,
    expired: bool,
    cx: &mut App,
    on_decision: impl Fn(app::ApprovalDecision, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_decision = Rc::new(on_decision);
    let theme = cx.theme();
    let (title, detail) = match approval.request() {
        app::ApprovalRequest::AgentCommand { approval } => {
            let unsandboxed = approval.unsandboxed;
            let reason = approval.reason.clone();
            let detail = v_flex()
                .gap_1()
                .child(
                    Label::new(SharedString::from(approval.command.join(" ")))
                        .font_family(theme.mono_font_family.clone())
                        .text_xs(),
                )
                .child(field_row(
                    t!("agent.approval.directory").into_owned(),
                    approval.working_directory.clone(),
                    theme,
                ))
                .when(unsandboxed, |detail| {
                    detail.child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .xsmall()
                                    .text_color(theme.warning),
                            )
                            .child(
                                Label::new(t!("agent.approval.unsandboxed").into_owned())
                                    .text_xs()
                                    .text_color(theme.warning),
                            ),
                    )
                })
                .when_some(reason, |detail, reason| {
                    detail.child(field_row(
                        t!("agent.approval.reason").into_owned(),
                        reason,
                        theme,
                    ))
                })
                .into_any_element();
            (t!("agent.approval.command").into_owned(), Some(detail))
        }
        app::ApprovalRequest::AgentPatch { approval } => {
            let files = approval.files.clone();
            let detail = v_flex().gap_1().children(files.into_iter().map(|file| {
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        Label::new(SharedString::from(file.path))
                            .font_family(theme.mono_font_family.clone())
                            .text_xs(),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Label::new(SharedString::from(format!("+{}", file.additions)))
                                    .text_xs()
                                    .text_color(theme.success),
                            )
                            .child(
                                Label::new(SharedString::from(format!("−{}", file.deletions)))
                                    .text_xs()
                                    .text_color(theme.danger),
                            ),
                    )
                    .into_any_element()
            }));
            (
                t!("agent.approval.patch_title", count = approval.files.len()).into_owned(),
                Some(detail.into_any_element()),
            )
        }
        _ => (t!("agent.approval.generic").into_owned(), None),
    };
    let reject = {
        let on_decision = on_decision.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_decision(app::ApprovalDecision::Deny, window, cx);
        }
    };
    let abort = {
        let on_decision = on_decision.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_decision(app::ApprovalDecision::Abort, window, cx);
        }
    };
    let approve = {
        let on_decision = on_decision.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_decision(app::ApprovalDecision::Approve, window, cx);
        }
    };
    let id = approval.id();
    v_flex()
        .gap_2()
        .p_3()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(theme.warning),
                )
                .child(Label::new(SharedString::from(title)).text_sm())
                .when(expired, |row| {
                    row.child(
                        Label::new(t!("agent.approval.expired").into_owned())
                            .text_xs()
                            .text_color(theme.danger),
                    )
                }),
        )
        .when_some(detail, |card, detail| card.child(detail))
        .child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new(SharedString::from(format!("agent-approval-reject-{id}")))
                        .ghost()
                        .with_size(control_size(cx))
                        .label(t!("agent.approval.deny").into_owned())
                        .disabled(expired)
                        .on_click(reject),
                )
                .child(
                    Button::new(SharedString::from(format!("agent-approval-abort-{id}")))
                        .ghost()
                        .with_size(control_size(cx))
                        .label(t!("agent.approval.abort").into_owned())
                        .disabled(expired)
                        .on_click(abort),
                )
                .child(
                    Button::new(SharedString::from(format!("agent-approval-approve-{id}")))
                        .primary()
                        .with_size(control_size(cx))
                        .label(t!("agent.approval.approve").into_owned())
                        .disabled(expired)
                        .on_click(approve),
                ),
        )
        .into_any_element()
}

fn field_row(label: String, value: String, theme: &Theme) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            Label::new(SharedString::from(label))
                .text_xs()
                .text_color(theme.muted_foreground),
        )
        .child(Label::new(SharedString::from(value)).text_xs())
        .into_any_element()
}

pub fn render_fallback(_cx: &mut App) -> AnyElement {
    div()
        .p_2()
        .child(gpui_kit::component::label::Label::new(""))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::SharedString;

    use super::{
        COMMAND_OUTPUT_MAX_LINES, JsonToken, TOOL_JSON_LIMIT_BYTES, json_highlights, pretty_json,
        visible_tail,
    };

    #[test]
    fn tool_arguments_are_pretty_printed_and_truncated() {
        let value = serde_json::json!({ "path": "src/main.rs", "depth": 2 });
        let (text, truncated) = pretty_json(&value, TOOL_JSON_LIMIT_BYTES);
        assert!(text.contains('\n'));
        assert!(!truncated);
        let (truncated_text, truncated) = pretty_json(&value, 12);
        assert!(truncated);
        assert!(truncated_text.len() <= 12);
        assert!(truncated_text.is_char_boundary(truncated_text.len()));
    }

    #[test]
    fn json_highlights_tell_keys_from_values() {
        let text = "{\n  \"path\": \"a.md\",\n  \"count\": 12,\n  \"ok\": true\n}";
        let highlights = json_highlights(text);
        let key = highlights
            .iter()
            .find(|(range, token)| *token == JsonToken::Key && &text[range.clone()] == "\"path\"");
        assert!(key.is_some());
        let string = highlights.iter().find(|(range, token)| {
            *token == JsonToken::String && &text[range.clone()] == "\"a.md\""
        });
        assert!(string.is_some());
        let number = highlights
            .iter()
            .find(|(range, token)| *token == JsonToken::Number && &text[range.clone()] == "12");
        assert!(number.is_some());
        let keyword = highlights
            .iter()
            .find(|(range, token)| *token == JsonToken::Keyword && &text[range.clone()] == "true");
        assert!(keyword.is_some());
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
}
