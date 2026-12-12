use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::rolling_number::{RollingMode, RollingNumber};

const COUNT_CAP: usize = 100;

#[derive(IntoElement)]
pub struct CountBadge {
    count: usize,
    id: Option<ElementId>,
    attention: bool,
}

impl CountBadge {
    pub fn new(count: usize) -> Self {
        Self {
            count,
            id: None,
            attention: false,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn attention(mut self, attention: bool) -> Self {
        self.attention = attention;
        self
    }
}

impl RenderOnce for CountBadge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let metrics = style.size_metrics(Size::Medium);
        let padding = style.size_metrics(Size::XSmall).button_padding_x;
        let text_metrics = style.typography(TypographyRole::Metadata, Size::XSmall);
        let background = if self.attention {
            colors.accent.default
        } else {
            colors.state.pressed
        };
        let foreground = if self.attention {
            colors.text.on_accent
        } else {
            colors.text.secondary
        };
        let label = SharedString::from(count_label(self.count));
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .h(metrics.checkbox)
            .min_w(metrics.checkbox)
            .px(padding)
            .rounded(style.radius.full)
            .bg(background)
            .text_color(foreground)
            .font_family(text_metrics.family)
            .text_size(text_metrics.size)
            .line_height(text_metrics.line_height)
            .font_weight(text_metrics.weight)
            .when(self.id.is_none(), |badge| badge.child(label.clone()))
            .when_some(self.id, |badge, id| {
                badge.child(
                    RollingNumber::new(id, label)
                        .value(self.count as f64)
                        .mode(RollingMode::PopIn)
                        .size(Size::XSmall)
                        .reserve("99+"),
                )
            })
    }
}

fn count_label(count: usize) -> String {
    if count >= COUNT_CAP {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::count_label;

    #[test]
    fn counts_at_or_above_one_hundred_show_ninety_nine_plus() {
        assert_eq!(count_label(0), "0");
        assert_eq!(count_label(9), "9");
        assert_eq!(count_label(99), "99");
        assert_eq!(count_label(100), "99+");
        assert_eq!(count_label(usize::MAX), "99+");
    }
}
