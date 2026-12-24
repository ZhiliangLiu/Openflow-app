use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, Sizable as _, Size, label::Label};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ClickEvent, ClipboardItem, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled, TestSupportExt as _, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept, status};
use super::status::StatusTone;
use super::{ActionButton, IconButton, action_button_sized, scaled, typography};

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
        let text = |name: &'static str, value: SharedString| {
            typography(
                Label::new(value)
                    .id(ElementId::NamedChild(parent_id.clone(), name.into()))
                    .selectable(true),
                TypographyRole::Body,
                size,
                cx,
            )
            .w_full()
            .min_w_0()
        };
        let copy = (self.tone == StatusTone::Danger).then(|| {
            let report = [
                self.title.as_ref(),
                Some(&self.message),
                self.detail.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(SharedString::as_str)
            .collect::<Vec<_>>()
            .join("\n");
            IconButton::new(
                ElementId::NamedChild(parent_id.clone(), "copy".into()),
                concept(Concept::Copy),
                rust_i18n::t!("shell.action.copy"),
            )
            .with_size(Size::Small)
            .confirming(concept(Concept::Copied))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(report.clone()));
            })
        });
        let line_height = scaled(
            theme
                .style
                .typography(TypographyRole::Body, size)
                .line_height,
            cx,
        );
        let message = h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex().h(line_height).flex_shrink_0().child(
                    Icon::new(status(self.tone))
                        .with_size(metrics.icon)
                        .text_color(color),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when_some(self.title, |body, title| {
                        body.child(
                            text("title", title)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.colors.text.primary),
                        )
                    })
                    .child(text("message", self.message).text_color(theme.colors.text.primary)),
            );
        let detail = self
            .detail
            .map(|detail| text("detail", detail).text_color(theme.colors.text.secondary));
        let close = self
            .dismissible
            .then_some(self.on_close)
            .flatten()
            .map(|on_close| {
                action_button_sized(
                    ElementId::NamedChild(parent_id.clone(), "close".into()),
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
            .role(Role::Alert)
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
                            .child(message)
                            .children(detail),
                    )
                    .children(self.action.map(|action| action.cursor_default()))
                    .children(copy.map(|copy| div().flex_shrink_0().child(copy)))
                    .children(close),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, ElementId, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div,
    };
    use std::sync::Arc;
    use theme::{ThemePreference, ThemeRegistry};

    use super::InlineAlert;
    use crate::design::StatusTone;

    struct AlertHost;

    impl Render for AlertHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    InlineAlert::new("failed", "The connection dropped")
                        .title("Generation failed")
                        .detail("socket closed")
                        .tone(StatusTone::Danger),
                )
                .child(InlineAlert::new("notice", "Saved").tone(StatusTone::Success))
        }
    }

    fn copy_id(alert: &'static str) -> ElementId {
        ElementId::NamedChild(Arc::new(alert.into()), "copy".into())
    }

    #[gpui_kit::test]
    fn error_alerts_copy_their_full_text(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| AlertHost);
            Root::new(view, window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(copy_id("notice")).is_none());
            window.click(copy_id("failed"), cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("Generation failed\nThe connection dropped\nsocket closed".to_owned())
            );
        });
    }
}
