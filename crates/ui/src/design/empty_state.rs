use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, RenderOnce, SharedString, Styled, StyledImage as _, TestSupportExt as _,
    Window, div, img, relative,
};
use theme::{AppTheme, Elevation, StyleTokens, TypographyRole};

use super::brand::card_media_radius;
use super::drop_zone::DropZone;
use super::generative_art::GenerativeArt;
use super::{scaled, typography};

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

    fn title_role(self) -> TypographyRole {
        match self {
            Self::Page => TypographyRole::SectionTitle,
            Self::Inline => TypographyRole::Body,
            Self::Compact => TypographyRole::Caption,
        }
    }

    fn title_weight(self) -> Option<FontWeight> {
        (self == Self::Inline).then_some(FontWeight::MEDIUM)
    }

    fn title_uses_primary(self) -> bool {
        self == Self::Inline
    }

    fn description_role(self) -> TypographyRole {
        match self {
            Self::Inline => TypographyRole::Caption,
            Self::Page | Self::Compact => TypographyRole::Body,
        }
    }

    fn icon_text_gap(self, style: &StyleTokens) -> gpui_kit::Pixels {
        match self {
            Self::Inline => style.space.control_padding_x,
            Self::Page | Self::Compact => style.space.control_gap,
        }
    }

    fn icon_span(self, style: &StyleTokens) -> gpui_kit::Pixels {
        style
            .typography(TypographyRole::Body, style.default_size)
            .line_height
    }

    fn action_gap(self, style: &StyleTokens) -> gpui_kit::Pixels {
        match self {
            Self::Inline => style.space.control_gap,
            Self::Page | Self::Compact => gpui_kit::Pixels::ZERO,
        }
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
    art: Option<GenerativeArt>,
    artwork: Option<SharedString>,
    drop_target: Option<DropZone>,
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
            artwork: None,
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

    pub fn art(mut self, art: Option<GenerativeArt>) -> Self {
        self.art = art;
        self
    }

    pub fn artwork(mut self, artwork: impl Into<SharedString>) -> Self {
        self.artwork = Some(artwork.into());
        self
    }

    pub fn drop_target(mut self, drop_target: Option<DropZone>) -> Self {
        self.drop_target = drop_target;
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(Size::Medium);
        let art_radius = card_media_radius(theme);
        let art = self.art.filter(|_| self.variant.shows_art());
        let artwork = self.artwork.filter(|_| self.variant.shows_art());
        let illustration = match self.variant {
            EmptyStateVariant::Page => Some(match (artwork, art) {
                (Some(path), fallback) => {
                    let artwork_id =
                        ElementId::NamedChild(Arc::new(self.id.clone()), "artwork".into());
                    div()
                        .relative()
                        .w(metrics.button_height * 7.5)
                        .max_w(relative(1.))
                        .aspect_ratio(4.0 / 3.0)
                        .rounded(theme.style.radius.card)
                        .border_1()
                        .border_color(theme.colors.border.subtle)
                        .shadow(theme.shadow(Elevation::Node))
                        .overflow_hidden()
                        .child(match fallback {
                            Some(art) => {
                                let loading = art.clone();
                                let failed = art;
                                img(path)
                                    .object_fit(ObjectFit::Cover)
                                    .size_full()
                                    .rounded(art_radius)
                                    .with_loading(move || {
                                        loading
                                            .clone()
                                            .size_full()
                                            .rounded(art_radius)
                                            .into_any_element()
                                    })
                                    .with_fallback(move || {
                                        failed
                                            .clone()
                                            .size_full()
                                            .rounded(art_radius)
                                            .into_any_element()
                                    })
                                    .id(artwork_id)
                                    .into_any_element()
                            }
                            None => img(path)
                                .object_fit(ObjectFit::Cover)
                                .size_full()
                                .rounded(art_radius)
                                .into_any_element(),
                        })
                        .into_any_element()
                }
                (None, Some(art)) => div()
                    .w(metrics.button_height * 5.)
                    .max_w(relative(1.))
                    .h(metrics.button_height * 3.75)
                    .rounded(theme.style.radius.card)
                    .border_1()
                    .border_color(theme.colors.border.subtle)
                    .overflow_hidden()
                    .child(art.size_full().rounded(art_radius))
                    .into_any_element(),
                (None, None) => div()
                    .size(metrics.button_height * 2.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.style.radius.full)
                    .bg(theme.colors.accent.subtle)
                    .child(
                        self.icon
                            .with_size(metrics.button_height)
                            .text_color(theme.colors.accent.text),
                    )
                    .into_any_element(),
            }),
            EmptyStateVariant::Inline => Some(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(scaled(self.variant.icon_span(&theme.style), cx))
                    .child(
                        self.icon
                            .with_size(metrics.icon)
                            .text_color(theme.colors.text.secondary),
                    )
                    .into_any_element(),
            ),
            EmptyStateVariant::Compact => None,
        };
        let title = typography(div().min_w_0(), self.variant.title_role(), size, cx)
            .when_some(self.variant.title_weight(), |title, weight| {
                title.font_weight(weight)
            })
            .when(self.variant.title_uses_primary(), |title| {
                title.text_color(theme.colors.text.primary)
            })
            .when(
                !self.variant.shows_art() && !self.variant.title_uses_primary(),
                |title| title.text_color(theme.colors.text.secondary),
            )
            .when(self.variant == EmptyStateVariant::Compact, |title| {
                title.truncate()
            })
            .child(self.title);
        let description = self.description.map(|description| {
            typography(div(), self.variant.description_role(), size, cx)
                .text_color(theme.colors.text.secondary)
                .child(description)
        });
        let content = v_flex()
            .min_w_0()
            .max_w(theme.style.layout.reading_width)
            .gap(theme.style.space.control_gap);
        match self.variant {
            EmptyStateVariant::Page => {
                let card = content
                    .w_full()
                    .items_center()
                    .text_center()
                    .children(illustration)
                    .child(title)
                    .children(description)
                    .children(self.action)
                    .children(self.drop_target);
                let body: AnyElement = card.into_any_element();
                v_flex()
                    .id(self.id)
                    .test_support()
                    .size_full()
                    .items_center()
                    .child(div().flex_grow(0.4))
                    .child(body)
                    .child(div().flex_grow(0.6))
            }
            EmptyStateVariant::Inline => h_flex()
                .id(self.id)
                .test_support()
                .w_full()
                .min_w_0()
                .items_start()
                .gap(self.variant.icon_text_gap(&theme.style))
                .children(illustration)
                .child(
                    content
                        .child(title)
                        .children(description)
                        .when_some(self.action, |content, action| {
                            content.child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .pt(self.variant.action_gap(&theme.style))
                                    .child(action),
                            )
                        })
                        .children(self.drop_target),
                ),
            EmptyStateVariant::Compact => h_flex()
                .id(self.id)
                .test_support()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(title)
                .children(self.action)
                .children(self.drop_target),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::FontWeight;
    use theme::{StyleTokens, TypographyRole};

    use super::EmptyStateVariant;

    #[test]
    fn only_page_empty_states_accept_art() {
        assert!(EmptyStateVariant::Page.shows_art());
        assert!(!EmptyStateVariant::Inline.shows_art());
        assert!(!EmptyStateVariant::Compact.shows_art());
    }

    #[test]
    fn inline_empty_states_use_body_metrics_with_tight_gaps() {
        let style = StyleTokens::default();
        let body = style.typography(TypographyRole::Body, style.default_size);
        assert_eq!(
            EmptyStateVariant::Inline.icon_span(&style),
            body.line_height
        );
        assert_eq!(
            EmptyStateVariant::Inline.icon_text_gap(&style),
            style.space.control_padding_x
        );
        assert_eq!(
            EmptyStateVariant::Inline.action_gap(&style),
            style.space.control_gap
        );
    }

    #[test]
    fn inline_empty_state_titles_are_emphasized_and_descriptions_are_captions() {
        assert_eq!(EmptyStateVariant::Inline.title_role(), TypographyRole::Body);
        assert_eq!(
            EmptyStateVariant::Inline.title_weight(),
            Some(FontWeight::MEDIUM)
        );
        assert!(EmptyStateVariant::Inline.title_uses_primary());
        assert_eq!(
            EmptyStateVariant::Inline.description_role(),
            TypographyRole::Caption
        );
    }

    #[test]
    fn page_and_compact_empty_states_keep_their_typography_and_gaps() {
        assert_eq!(
            EmptyStateVariant::Page.title_role(),
            TypographyRole::SectionTitle
        );
        assert_eq!(
            EmptyStateVariant::Compact.title_role(),
            TypographyRole::Caption
        );
        assert_eq!(EmptyStateVariant::Page.title_weight(), None);
        assert_eq!(EmptyStateVariant::Compact.title_weight(), None);
        assert!(!EmptyStateVariant::Page.title_uses_primary());
        assert!(!EmptyStateVariant::Compact.title_uses_primary());
        assert_eq!(
            EmptyStateVariant::Page.description_role(),
            TypographyRole::Body
        );
        assert_eq!(
            EmptyStateVariant::Compact.description_role(),
            TypographyRole::Body
        );
        let style = StyleTokens::default();
        assert_eq!(
            EmptyStateVariant::Page.icon_text_gap(&style),
            style.space.control_gap
        );
        assert_eq!(
            EmptyStateVariant::Compact.icon_text_gap(&style),
            style.space.control_gap
        );
    }
}
