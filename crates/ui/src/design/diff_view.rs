use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::typography;
use crate::format;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineTone {
    Context,
    Added,
    Removed,
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    tone: DiffLineTone,
    line: Option<u32>,
    text: SharedString,
    skipped: u32,
}

impl DiffLine {
    pub fn new(
        tone: DiffLineTone,
        line: Option<u32>,
        text: impl Into<SharedString>,
        skipped: u32,
    ) -> Self {
        Self {
            tone,
            line,
            text: text.into(),
            skipped,
        }
    }

    pub fn gap(skipped: u32) -> Self {
        Self {
            tone: DiffLineTone::Gap,
            line: None,
            text: SharedString::from(""),
            skipped,
        }
    }
}

struct DiffRowStyle {
    prefix: &'static str,
    prefix_color: Hsla,
    text_color: Hsla,
    background: Option<Hsla>,
}

impl DiffLineTone {
    fn row_style(self, theme: &AppTheme) -> Option<DiffRowStyle> {
        match self {
            Self::Context => Some(DiffRowStyle {
                prefix: " ",
                prefix_color: theme.colors.text.muted,
                text_color: theme.colors.text.muted,
                background: None,
            }),
            Self::Added => Some(DiffRowStyle {
                prefix: "+",
                prefix_color: theme.colors.status.success,
                text_color: theme.colors.text.primary,
                background: Some(theme.surface_tint(theme.colors.status.success)),
            }),
            Self::Removed => Some(DiffRowStyle {
                prefix: "−",
                prefix_color: theme.colors.status.danger,
                text_color: theme.colors.text.primary,
                background: Some(theme.surface_tint(theme.colors.status.danger)),
            }),
            Self::Gap => None,
        }
    }
}

#[derive(IntoElement)]
pub struct DiffView {
    id: ElementId,
    lines: Vec<DiffLine>,
    omitted_lines: usize,
    binary: bool,
    size: Option<Size>,
}

impl DiffView {
    pub fn new(id: impl Into<ElementId>, lines: impl IntoIterator<Item = DiffLine>) -> Self {
        Self {
            id: id.into(),
            lines: lines.into_iter().collect(),
            omitted_lines: 0,
            binary: false,
            size: None,
        }
    }

    pub fn omitted_lines(mut self, count: usize) -> Self {
        self.omitted_lines = count;
        self
    }

    pub fn binary(mut self, binary: bool) -> Self {
        self.binary = binary;
        self
    }
}

impl Sizable for DiffView {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl RenderOnce for DiffView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = self.size.unwrap_or(theme.style.default_size);
        if self.binary {
            return typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(t!("design.diff.binary").into_owned()))
                .into_any_element();
        }
        let gap = theme.style.space.field_detail_gap;
        let gutter = theme.style.space.control_height;
        let mut column = v_flex().w_full().min_w_0();
        for (index, line) in self.lines.into_iter().enumerate() {
            let row_id =
                ElementId::NamedChild(Arc::new(self.id.clone()), format!("line-{index}").into());
            match line.tone.row_style(theme) {
                Some(style) => {
                    let line_number = line
                        .line
                        .map(|number| format::integer(i64::from(number)))
                        .unwrap_or_default();
                    column = column.child(
                        h_flex()
                            .id(row_id)
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap(gap)
                            .py(gap / 2.)
                            .px(gap)
                            .rounded(theme.style.radius.xs)
                            .when_some(style.background, |row, background| row.bg(background))
                            .child(
                                h_flex().w(gutter).flex_shrink_0().justify_end().child(
                                    typography(div(), TypographyRole::Code, size, cx)
                                        .text_color(theme.colors.text.muted)
                                        .child(SharedString::from(line_number)),
                                ),
                            )
                            .child(
                                typography(div().flex_shrink_0(), TypographyRole::Code, size, cx)
                                    .text_color(style.prefix_color)
                                    .child(SharedString::from(style.prefix)),
                            )
                            .child(
                                typography(
                                    div().flex_1().min_w_0(),
                                    TypographyRole::Code,
                                    size,
                                    cx,
                                )
                                .text_color(style.text_color)
                                .child(line.text),
                            ),
                    );
                }
                None => {
                    let label = if line.skipped == 0 {
                        SharedString::from("⋯")
                    } else if line.skipped == 1 {
                        SharedString::from(
                            t!("design.diff.gap_one", count = format::integer(1)).into_owned(),
                        )
                    } else {
                        SharedString::from(
                            t!(
                                "design.diff.gap",
                                count = format::integer(i64::from(line.skipped))
                            )
                            .into_owned(),
                        )
                    };
                    column = column.child(
                        h_flex()
                            .id(row_id)
                            .w_full()
                            .min_w_0()
                            .justify_center()
                            .py(gap)
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(label),
                            ),
                    );
                }
            }
        }
        if self.omitted_lines > 0 {
            let caption = if self.omitted_lines == 1 {
                t!("design.diff.omitted_one", count = format::integer(1)).into_owned()
            } else {
                t!(
                    "design.diff.omitted",
                    count = format::integer(self.omitted_lines as i64)
                )
                .into_owned()
            };
            column = column.child(
                typography(
                    div().w_full().min_w_0().pt(gap),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(caption)),
            );
        }
        column.into_any_element()
    }
}
