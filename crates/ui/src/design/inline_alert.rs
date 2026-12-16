use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, Sizable as _, Size, alert::Alert};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, Styled, TestSupportExt as _, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept, status};
use super::status::StatusTone;
use super::{ActionButton, action_button_sized, typography};

type CloseHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct InlineAlert {
    id: ElementId,
    tone: StatusTone,
    message: SharedString,
    title: Option<SharedString>,
    detail: Option<SharedString>,
    action: Option<ActionButton>,
    dismissible: bool,
    on_close: Option<CloseHandler>,
}

impl InlineAlert {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            tone: StatusTone::Info,
            message: message.into(),
            title: None,
            detail: None,
            action: None,
            dismissible: false,
            on_close: None,
        }
    }

    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(mut self, action: ActionButton) -> Self {
        self.action = Some(action);
        self
    }

    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    pub fn on_close(
        mut self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Box::new(on_close));
        self
    }
}

impl RenderOnce for InlineAlert {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let color = self.tone.color(theme);
        let parent_id = Arc::new(self.id.clone());
        let single_line = self.detail.is_none() && self.title.is_none();
        let alert = typography(
            Alert::new(
                ElementId::NamedChild(parent_id.clone(), "message".into()),
                self.message,
            )
            .icon(
                Icon::new(status(self.tone))
                    .with_size(metrics.icon)
                    .text_color(color),
            )
            .when_some(self.title, |alert, title| alert.title(title)),
            TypographyRole::Body,
            size,
            cx,
        )
        .min_w_0()
        .p(Pixels::ZERO)
        .border(Pixels::ZERO)
        .rounded(Pixels::ZERO)
        .bg(theme.transparent())
        .text_color(theme.colors.text.primary);
        let close = self
            .dismissible
            .then_some(self.on_close)
            .flatten()
            .map(|on_close| {
                action_button_sized(
                    ElementId::NamedChild(parent_id, "close".into()),
                    true,
                    Size::Small,
                    cx,
                )
                .ghost()
                .icon(concept(Concept::Close))
                .tooltip(rust_i18n::t!("shell.action.close"))
                .accessibility_label(rust_i18n::t!("shell.action.close"))
                .cursor_default()
                .flex_shrink_0()
                .on_click(on_close)
            });
        let border_width = theme.style.border.width;
        h_flex()
            .id(self.id)
            .test_support()
            .w_full()
            .min_w_0()
            .bg(theme.surface_tint(color))
            .rounded(theme.style.radius.md)
            .border_l(border_width * 3.)
            .border_color(color)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .when(single_line, |row| row.items_center())
                    .when(!single_line, |row| row.items_start())
                    .gap(theme.style.space.control_gap)
                    .pt(theme.style.space.control_gap)
                    .pb(theme.style.space.control_gap)
                    .pr(theme.style.space.panel_padding)
                    .pl((theme.style.space.panel_padding - border_width * 2.).max(Pixels::ZERO))
                    .rounded(theme.style.radius.md)
                    .border_t(border_width)
                    .border_r(border_width)
                    .border_b(border_width)
                    .border_color(theme.colors.border.subtle)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(alert)
                            .when_some(self.detail, |body, detail| {
                                body.child(
                                    typography(div(), TypographyRole::Body, size, cx)
                                        .text_color(theme.colors.text.secondary)
                                        .child(detail),
                                )
                            }),
                    )
                    .children(self.action.map(|action| action.cursor_default()))
                    .children(close),
            )
    }
}
