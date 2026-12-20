use gpui_kit::base::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept};
use super::{IconButton, typography};

#[derive(IntoElement)]
pub struct PanelHeader {
    id: ElementId,
    title: Option<SharedString>,
    title_tooltip: Option<SharedString>,
    editor: Option<AnyElement>,
    back: Option<AnyElement>,
    trailing: Vec<AnyElement>,
}

impl PanelHeader {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            title_tooltip: None,
            editor: None,
            back: None,
            trailing: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn title_tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.title_tooltip = Some(tooltip.into());
        self
    }

    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.editor = Some(editor.into_any_element());
        self
    }

    pub fn back(
        mut self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some(
            IconButton::new(id, concept(Concept::Back), label)
                .on_click(on_click)
                .into_any_element(),
        );
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing.push(trailing.into_any_element());
        self
    }
}

impl RenderOnce for PanelHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let style = &theme.style;
        let size = style.default_size;
        let Self {
            id,
            title,
            title_tooltip,
            editor,
            back,
            trailing,
        } = self;
        let content = editor.or_else(|| {
            let title = title?;
            let tooltip = title_tooltip.unwrap_or_else(|| title.clone());
            Some(
                typography(
                    div()
                        .id(id)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .tooltip(move |window, cx| {
                            Tooltip::new(tooltip.clone()).build(window, cx)
                        }),
                    TypographyRole::PanelTitle,
                    size,
                    cx,
                )
                .child(title)
                .into_any_element(),
            )
        });
        h_flex()
            .w_full()
            .min_w_0()
            .h(style.layout.panel_header_height)
            .flex_shrink_0()
            .items_center()
            .gap(style.layout.panel_header_gap)
            .px(style.layout.panel_header_padding_x)
            .border_b(style.border.width)
            .border_color(theme.colors.border.subtle)
            .when_some(back, |header, back| header.child(back))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .when_some(content, |area, content| area.child(content)),
            )
            .when(!trailing.is_empty(), |header| {
                header.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(style.space.field_detail_gap)
                        .children(trailing),
                )
            })
    }
}
