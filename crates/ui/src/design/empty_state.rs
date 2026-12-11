use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, RenderOnce, SharedString, Styled, StyledImage as _,
    TestSupportExt as _, Window, div, img, relative,
};
use theme::{AppTheme, Elevation, TypographyRole};

use crate::motion::{self, MotionEasing};

use super::drop_zone::DropZone;
use super::generative_art::GenerativeArt;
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let animate_reveal = self.variant.shows_art() && !cx.reduce_motion() && {
            let active = window.is_window_active();
            let key = ElementId::NamedChild(Arc::new(self.id.clone()), "reveal-latch".into());
            *window.use_keyed_state(key, cx, |_, _| active).read(cx)
        };
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(Size::Medium);
        let motion_tokens = theme.style.motion;
        let art = self.art.filter(|_| self.variant.shows_art());
        let artwork = self.artwork.filter(|_| self.variant.shows_art());
        let illustration = match self.variant {
            EmptyStateVariant::Page => Some(match (artwork, art) {
                (Some(path), fallback) => div()
                    .relative()
                    .w(metrics.button_height * 7.5)
                    .max_w(relative(1.))
                    .aspect_ratio(4.0 / 3.0)
                    .rounded(theme.style.radius.card)
                    .border_1()
                    .border_color(theme.colors.border.subtle)
                    .shadow(theme.shadow(Elevation::Node))
                    .overflow_hidden()
                    .when_some(fallback, |frame, art| {
                        frame.child(div().absolute().inset_0().child(art.size_full()))
                    })
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(img(path).object_fit(ObjectFit::Cover).size_full()),
                    )
                    .into_any_element(),
                (None, Some(art)) => div()
                    .w(metrics.button_height * 5.)
                    .max_w(relative(1.))
                    .h(metrics.button_height * 3.75)
                    .rounded(theme.style.radius.card)
                    .border_1()
                    .border_color(theme.colors.border.subtle)
                    .overflow_hidden()
                    .child(art.size_full())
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
                self.icon
                    .with_size(metrics.icon)
                    .text_color(theme.colors.text.secondary)
                    .into_any_element(),
            ),
            EmptyStateVariant::Compact => None,
        };
        let title = typography(
            div().min_w_0(),
            match self.variant {
                EmptyStateVariant::Page => TypographyRole::SectionTitle,
                EmptyStateVariant::Inline => TypographyRole::Body,
                EmptyStateVariant::Compact => TypographyRole::Caption,
            },
            size,
            cx,
        )
        .when(!self.variant.shows_art(), |title| {
            title.text_color(theme.colors.text.secondary)
        })
        .when(self.variant == EmptyStateVariant::Compact, |title| {
            title.truncate()
        })
        .child(self.title);
        let description = self.description.map(|description| {
            typography(div(), TypographyRole::Body, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(description)
        });
        let content = v_flex()
            .min_w_0()
            .max_w(theme.style.layout.reading_width)
            .gap(theme.style.space.control_gap);
        match self.variant {
            EmptyStateVariant::Page => {
                let reveal_id = ElementId::NamedChild(Arc::new(self.id.clone()), "reveal".into());
                let card = content
                    .w_full()
                    .items_center()
                    .text_center()
                    .children(illustration)
                    .child(title)
                    .children(description)
                    .children(self.action)
                    .children(self.drop_target);
                let body: AnyElement = if animate_reveal {
                    let easing = motion::easing(MotionEasing::Enter, cx);
                    let distance = motion_tokens.distance_short;
                    card.with_animation(
                        reveal_id,
                        Animation::new(motion_tokens.normal)
                            .with_easing(move |progress| easing.sample(progress)),
                        move |element, delta| {
                            let delta = delta.clamp(0.0, 1.0);
                            element
                                .relative()
                                .top(distance * (1.0 - delta))
                                .opacity(delta)
                        },
                    )
                    .into_any_element()
                } else {
                    card.into_any_element()
                };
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
                .gap(theme.style.space.control_gap)
                .children(illustration)
                .child(
                    content
                        .child(title)
                        .children(description)
                        .children(self.action)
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
    use super::EmptyStateVariant;

    #[test]
    fn only_page_empty_states_accept_art() {
        assert!(EmptyStateVariant::Page.shows_art());
        assert!(!EmptyStateVariant::Inline.shows_art());
        assert!(!EmptyStateVariant::Compact.shows_art());
    }
}
