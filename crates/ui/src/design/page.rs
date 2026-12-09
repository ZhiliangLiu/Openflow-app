use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::{IconName, button::ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::action_button;
use super::surface::{Surface, SurfaceVariant};
use super::typography;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageWidth {
    Reading,
    #[default]
    Wide,
    Browse,
    Full,
}

impl PageWidth {
    fn max_width(self, theme: &AppTheme) -> Option<Pixels> {
        match self {
            Self::Reading => Some(theme.style.layout.reading_width),
            Self::Wide => Some(theme.style.layout.wide_width),
            Self::Browse => Some(theme.style.layout.browse_max_width),
            Self::Full => None,
        }
    }
}

type BackHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct PageScaffold {
    id: ElementId,
    title: Option<SharedString>,
    count: Option<SharedString>,
    description: Option<SharedString>,
    back: Option<(SharedString, BackHandler)>,
    actions: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    footer: Option<AnyElement>,
    hero: Option<AnyElement>,
    width: PageWidth,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl PageScaffold {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            count: None,
            description: None,
            back: None,
            actions: None,
            toolbar: None,
            footer: None,
            hero: None,
            width: PageWidth::default(),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn back(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some((label.into(), Rc::new(on_click)));
        self
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn hero(mut self, hero: impl IntoElement) -> Self {
        self.hero = Some(hero.into_any_element());
        self
    }

    pub fn width(mut self, width: PageWidth) -> Self {
        self.width = width;
        self
    }

    fn header(&self, theme: &AppTheme, cx: &App) -> Option<AnyElement> {
        if self.hero.is_some() || self.title.is_none() {
            return None;
        }
        let size = theme.style.default_size;
        let title = self
            .title
            .clone()
            .map(|title| typography(div(), TypographyRole::PageTitle, size, cx).child(title));
        let count = self.count.clone().map(|count| {
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.muted)
                .child(count)
        });
        let back = self.back.as_ref().map(|(label, handler)| {
            let handler = handler.clone();
            let id = ElementId::NamedChild(Arc::new(self.id.clone()), "back".into());
            action_button(id, true, cx)
                .ghost()
                .icon(IconName::ChevronLeft)
                .label(label.clone())
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let description = self.description.clone().map(|description| {
            typography(div(), TypographyRole::Body, size, cx)
                .max_w(theme.style.layout.reading_width)
                .text_color(theme.colors.text.secondary)
                .child(description)
        });
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .children(back)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.section_gap)
                        .child(
                            h_flex()
                                .items_center()
                                .min_w_0()
                                .gap(theme.style.space.control_gap)
                                .children(title)
                                .children(count),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .flex_shrink_0()
                                .gap(theme.style.space.control_gap)
                                .when_some(self.actions.as_ref(), |row, actions| {
                                    row.child(actions.clone())
                                }),
                        ),
                )
                .children(description)
                .into_any_element(),
        )
    }
}

impl Styled for PageScaffold {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for PageScaffold {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for PageScaffold {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let layout = theme.style.layout;
        let max_width = self.width.max_width(theme);
        let header = self.header(theme, cx);
        let hero = self.hero;
        let toolbar = self.toolbar;
        let footer = self.footer;
        let style = self.style;
        v_flex()
            .size_full()
            .pt(layout.page_padding_top)
            .pb(layout.page_padding_bottom)
            .px(layout.page_padding_x)
            .when_some(hero.or(header), |page, header| {
                page.child(page_column(max_width, header))
            })
            .when_some(toolbar, |page, toolbar| {
                page.child(page_column(max_width, toolbar))
            })
            .child(
                div()
                    .id(self.id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(page_column(
                        max_width,
                        div()
                            .w_full()
                            .min_w_0()
                            .children(self.children)
                            .into_any_element(),
                    )),
            )
            .when_some(footer, |page, footer| {
                page.child(page_column(max_width, footer))
            })
            .refine_style(&style)
    }
}

fn page_column(max_width: Option<Pixels>, child: AnyElement) -> Div {
    let column = div().w_full().min_w_0().child(child);
    match max_width {
        Some(width) => column.max_w(width).mx_auto(),
        None => column,
    }
}

#[derive(IntoElement)]
pub struct SectionHeader {
    title: SharedString,
    description: Option<SharedString>,
    trailing: Option<AnyElement>,
}

impl SectionHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            trailing: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::SectionTitle, size, cx).child(self.title),
                    )
                    .children(self.trailing),
            )
            .when_some(self.description, |header, description| {
                header.child(
                    typography(div(), TypographyRole::Body, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(description),
                )
            })
    }
}

#[derive(IntoElement)]
pub struct FloatingToolbar {
    id: ElementId,
    children: Vec<AnyElement>,
}

impl FloatingToolbar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for FloatingToolbar {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for FloatingToolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let metrics = theme.style.size_metrics(theme.style.default_size);
        div().id(self.id).child(
            Surface::new()
                .variant(SurfaceVariant::Floating)
                .padding(theme.style.space.control_gap)
                .child(
                    h_flex()
                        .items_center()
                        .h(metrics.button_height)
                        .gap(theme.style.space.control_gap)
                        .children(self.children),
                ),
        )
    }
}

#[derive(IntoElement)]
pub struct ToolbarSeparator;

impl ToolbarSeparator {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ToolbarSeparator {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for ToolbarSeparator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let metrics = theme.style.size_metrics(theme.style.default_size);
        div()
            .w(theme.style.border.width)
            .h(metrics.button_height)
            .flex_shrink_0()
            .bg(theme.colors.border.subtle)
    }
}

#[cfg(test)]
mod tests {
    use super::PageWidth;
    use theme::{ThemePreference, ThemeRegistry};

    #[test]
    fn page_widths_use_their_layout_tokens() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let layout = theme.style.layout;
        assert_eq!(
            PageWidth::Reading.max_width(&theme),
            Some(layout.reading_width)
        );
        assert_eq!(PageWidth::Wide.max_width(&theme), Some(layout.wide_width));
        assert_eq!(
            PageWidth::Browse.max_width(&theme),
            Some(layout.browse_max_width)
        );
        assert_eq!(PageWidth::Full.max_width(&theme), None);
    }
}
