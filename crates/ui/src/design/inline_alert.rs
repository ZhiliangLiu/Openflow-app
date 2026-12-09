use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::status::StatusTone;
use super::{icon_button, typography};

type CloseHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct InlineAlert {
    id: ElementId,
    tone: StatusTone,
    message: SharedString,
    title: Option<SharedString>,
    detail: Option<SharedString>,
    action: Option<AnyElement>,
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

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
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
        self.on_close = Some(Rc::new(on_close));
        self
    }
}

impl RenderOnce for InlineAlert {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let color = self.tone.color(theme);
        let icon = match self.tone {
            StatusTone::Neutral | StatusTone::Info => IconName::Info,
            StatusTone::Success => IconName::CircleCheck,
            StatusTone::Warning => IconName::TriangleAlert,
            StatusTone::Danger => IconName::CircleX,
            StatusTone::Running => IconName::LoaderCircle,
        };
        let close = self
            .dismissible
            .then_some(self.on_close)
            .flatten()
            .map(|on_close| {
                icon_button(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "close".into()),
                    IconName::Close,
                    rust_i18n::t!("shell.action.close"),
                    true,
                    cx,
                )
                .xsmall()
                .flex_shrink_0()
                .on_click(move |event, window, cx| on_close(event, window, cx))
            });
        h_flex()
            .id(self.id)
            .role(Role::Alert)
            .w_full()
            .min_w_0()
            .items_start()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.panel_padding)
            .py(theme.style.space.control_gap)
            .bg(theme.colors.surface.panel)
            .rounded(theme.style.radius.md)
            .border_l(px(3.))
            .border_color(color)
            .child(
                div()
                    .flex_shrink_0()
                    .pt(theme.style.space.control_gap)
                    .child(Icon::new(icon).with_size(metrics.icon).text_color(color)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .when_some(self.title, |body, title| {
                        body.child(
                            typography(div(), TypographyRole::FieldLabel, size, cx)
                                .text_color(theme.colors.text.primary)
                                .child(title),
                        )
                    })
                    .child(
                        typography(div(), TypographyRole::Body, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(self.message),
                    )
                    .when_some(self.detail, |body, detail| {
                        body.child(
                            typography(div(), TypographyRole::Body, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(SharedString::from(format!("\u{201c}{detail}\u{201d}"))),
                        )
                    }),
            )
            .children(self.action)
            .children(close)
    }
}
