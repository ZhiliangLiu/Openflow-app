use gpui_kit::base::StyledExt as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString,
    StyleRefinement, Styled, Window, div, px,
};
use rust_i18n::t;
use theme::{AppTheme, StyleTokens, TypographyRole};

use super::{link_button, scaled, typography};

type ClearHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn bar_height(style: &StyleTokens) -> Pixels {
    style.space.control_height + style.font.size_lg
}

#[derive(IntoElement)]
pub struct FilterBar {
    id: SharedString,
    search: Option<AnyElement>,
    filters: Option<AnyElement>,
    sort: Option<AnyElement>,
    view: Option<AnyElement>,
    tags: Vec<Tag>,
    clear: Option<ClearHandler>,
    style: StyleRefinement,
}

impl FilterBar {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            search: None,
            filters: None,
            sort: None,
            view: None,
            tags: Vec::new(),
            clear: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn search(mut self, search: impl IntoElement) -> Self {
        self.search = Some(search.into_any_element());
        self
    }

    pub fn filters(mut self, filters: impl IntoElement) -> Self {
        self.filters = Some(filters.into_any_element());
        self
    }

    pub fn sort(mut self, sort: impl IntoElement) -> Self {
        self.sort = Some(sort.into_any_element());
        self
    }

    pub fn view(mut self, view: impl IntoElement) -> Self {
        self.view = Some(view.into_any_element());
        self
    }

    pub fn active_tags(
        mut self,
        tags: Vec<Tag>,
        on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.tags = tags;
        self.clear = Some(Box::new(on_clear));
        self
    }
}

impl Styled for FilterBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for FilterBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let style = &theme.style;
        let gap = scaled(style.space.control_gap, cx);
        let clear_id = format!("{}-clear", self.id);
        let row = h_flex()
            .w_full()
            .min_w_0()
            .h(scaled(bar_height(style), cx))
            .items_center()
            .justify_between()
            .gap(scaled(style.space.section_gap, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(gap)
                    .when_some(self.search, |left, search| {
                        left.child(div().flex_1().min_w(px(240.)).max_w(px(320.)).child(search))
                    })
                    .when_some(self.filters, |left, filters| left.child(filters)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .when_some(self.sort, |right, sort| right.child(sort))
                    .when_some(self.view, |right, view| right.child(view)),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(row)
            .when(!self.tags.is_empty(), |bar| {
                bar.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .children(self.tags)
                        .when_some(self.clear, |tags, handler| {
                            tags.child(
                                link_button(clear_id, true, cx)
                                    .label(t!("design.filter.clear_all"))
                                    .on_click(handler),
                            )
                        }),
                )
            })
            .refine_style(&self.style)
    }
}

#[derive(IntoElement)]
pub struct SelectionBar {
    id: SharedString,
    count: usize,
    clear: Option<ClearHandler>,
    actions: Option<AnyElement>,
    danger: Option<AnyElement>,
    style: StyleRefinement,
}

impl SelectionBar {
    pub fn new(id: impl Into<SharedString>, count: usize) -> Self {
        Self {
            id: id.into(),
            count,
            clear: None,
            actions: None,
            danger: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn on_clear(
        mut self,
        on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.clear = Some(Box::new(on_clear));
        self
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub fn danger(mut self, danger: impl IntoElement) -> Self {
        self.danger = Some(danger.into_any_element());
        self
    }
}

impl Styled for SelectionBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SelectionBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let style = &theme.style;
        let size = style.default_size;
        let gap = scaled(style.space.control_gap, cx);
        let clear_id = format!("{}-deselect", self.id);
        h_flex()
            .w_full()
            .min_w_0()
            .h(scaled(bar_height(style), cx))
            .items_center()
            .justify_between()
            .gap(scaled(style.space.section_gap, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(gap)
                    .child(
                        typography(div(), TypographyRole::Control, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(t!("design.selection.count", count = self.count).into_owned()),
                    )
                    .when_some(self.clear, |left, handler| {
                        left.child(
                            link_button(clear_id, true, cx)
                                .label(t!("design.selection.deselect"))
                                .on_click(handler),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .when_some(self.actions, |right, actions| right.child(actions))
                    .when_some(self.danger, |right, danger| right.child(danger)),
            )
            .refine_style(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use theme::{StyleTheme, StyleTokens};

    use super::bar_height;

    #[test]
    fn the_bar_height_follows_the_control_height_and_type_size() {
        assert_eq!(
            f32::from(bar_height(StyleTokens::for_style(StyleTheme::Precision))),
            40.
        );
        assert_eq!(
            f32::from(bar_height(StyleTokens::for_style(StyleTheme::Tactile))),
            48.
        );
    }
}
