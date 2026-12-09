use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString,
    Styled, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::typography;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmptyStateVariant {
    #[default]
    Page,
    Inline,
    Compact,
}

impl EmptyStateVariant {
    fn shows_art(self) -> bool {
        matches!(self, Self::Page)
    }
}

#[derive(IntoElement)]
pub struct EmptyState {
    id: ElementId,
    variant: EmptyStateVariant,
    icon: Icon,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
    art: Option<AnyElement>,
    drop_target: Option<AnyElement>,
}

impl EmptyState {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<Icon>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            variant: EmptyStateVariant::default(),
            icon: icon.into(),
            title: title.into(),
            description: None,
            action: None,
            art: None,
            drop_target: None,
        }
    }

    pub fn variant(mut self, variant: EmptyStateVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    pub fn art(mut self, art: impl IntoElement) -> Self {
        self.art = Some(art.into_any_element());
        self
    }

    pub fn drop_target(mut self, drop_target: impl IntoElement) -> Self {
        self.drop_target = Some(drop_target.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let art = self.art.filter(|_| self.variant.shows_art());
        let illustration = match (self.variant, art) {
            (EmptyStateVariant::Page, Some(art)) => Some(
                div()
                    .w(art_width(theme))
                    .h(art_height(theme))
                    .child(art)
                    .into_any_element(),
            ),
            (EmptyStateVariant::Page, None) => Some(
                div()
                    .size(metrics.button_height * 2.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.style.radius.full)
                    .bg(theme.colors.accent.subtle)
                    .child(self.icon.clone().with_size(metrics.button_height))
                    .into_any_element(),
            ),
            (EmptyStateVariant::Inline, Some(_)) | (EmptyStateVariant::Inline, None) => Some(
                self.icon
                    .clone()
                    .with_size(metrics.icon)
                    .text_color(theme.colors.text.secondary)
                    .into_any_element(),
            ),
            (EmptyStateVariant::Compact, Some(_)) | (EmptyStateVariant::Compact, None) => None,
        };
        let title = typography(
            div(),
            match self.variant {
                EmptyStateVariant::Page => TypographyRole::SectionTitle,
                EmptyStateVariant::Inline => TypographyRole::Body,
                EmptyStateVariant::Compact => TypographyRole::Caption,
            },
            size,
            cx,
        )
        .when(!matches!(self.variant, EmptyStateVariant::Page), |title| {
            title.text_color(theme.colors.text.secondary)
        })
        .child(self.title);
        let description = self.description.map(|description| {
            typography(div(), TypographyRole::Body, size, cx)
                .max_w(theme.style.layout.reading_width)
                .text_color(theme.colors.text.secondary)
                .child(description)
        });
        let content = v_flex()
            .min_w_0()
            .max_w(theme.style.layout.reading_width)
            .items_center()
            .gap(theme.style.space.control_gap)
            .children(illustration)
            .child(title)
            .children(description)
            .children(self.action)
            .children(self.drop_target)
            .into_any_element();
        match self.variant {
            EmptyStateVariant::Page => v_flex()
                .id(self.id)
                .w_full()
                .h_full()
                .items_center()
                .child(div().flex_grow(0.4))
                .child(content)
                .child(div().flex_grow(0.6)),
            EmptyStateVariant::Inline => h_flex()
                .id(self.id)
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(content),
            EmptyStateVariant::Compact => h_flex().id(self.id).w_full().min_w_0().child(content),
        }
    }
}

fn art_width(theme: &AppTheme) -> Pixels {
    theme
        .style
        .size_metrics(theme.style.default_size)
        .button_height
        * 5.
}

fn art_height(theme: &AppTheme) -> Pixels {
    theme
        .style
        .size_metrics(theme.style.default_size)
        .button_height
        * 3.75
}

#[cfg(test)]
mod tests {
    use super::EmptyStateVariant;

    #[test]
    fn only_page_empty_states_accept_art() {
        assert!(EmptyStateVariant::Page.shows_art());
        assert!(!EmptyStateVariant::Inline.shows_art());
        assert!(!EmptyStateVariant::Compact.shows_art());
    }
}
