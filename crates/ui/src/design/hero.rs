extern crate gpui_kit as gpui;
use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, InteractiveElement as _, IntoElement,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, relative,
};
use theme::{AppTheme, TypographyRole};

use crate::design::typography;
use crate::layout::{HeightClass, WindowClass};

use super::generative_art::GenerativeArt;

const HERO_TITLE_LEVEL: usize = 1;
const HERO_ART_PROPORTION: f32 = 0.4;
const HERO_ART_ASPECT: f32 = 4.0 / 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeroHeaderVariant {
    #[default]
    Display,
    Hero,
}

#[derive(IntoElement)]
pub struct HeroHeader {
    id: ElementId,
    title: SharedString,
    variant: HeroHeaderVariant,
    subtitle: Option<SharedString>,
    art: Option<GenerativeArt>,
    wash: bool,
    first_reveal: bool,
    children: Vec<AnyElement>,
}

impl HeroHeader {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            variant: HeroHeaderVariant::Display,
            subtitle: None,
            art: None,
            wash: false,
            first_reveal: false,
            children: Vec::new(),
        }
    }

    pub fn variant(mut self, variant: HeroHeaderVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn art(mut self, art: Option<GenerativeArt>) -> Self {
        self.art = art;
        self
    }

    pub fn wash(mut self, wash: bool) -> Self {
        self.wash = wash;
        self
    }

    pub fn first_reveal(mut self, first_reveal: bool) -> Self {
        self.first_reveal = first_reveal;
        self
    }
}

impl ParentElement for HeroHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for HeroHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reveal =
            Self::reveal_eligibility(&self.id, self.first_reveal, self.variant, window, cx);
        let viewport = window.viewport_size();
        let window_class = WindowClass::from_width(viewport.width);
        let height_class = HeightClass::from_height(viewport.height);
        let short = height_class == HeightClass::Short;
        let role = match (short, self.variant) {
            (true, HeroHeaderVariant::Display) => TypographyRole::PageTitle,
            (false, HeroHeaderVariant::Display) => TypographyRole::Display,
            (_, HeroHeaderVariant::Hero) => TypographyRole::Hero,
        };

        let (text_primary, text_secondary, title_gap, section_gap, card_radius, motion) = {
            let theme = cx.global::<AppTheme>();
            let style = &theme.style;
            (
                theme.colors.text.primary,
                theme.colors.text.secondary,
                style.space.control_gap,
                style.layout.section_gap,
                style.radius.card,
                style.motion,
            )
        };
        let (rail_cap, wash) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.style.layout.rail_width * 2.0,
                (self.wash && self.art.is_none()).then(|| theme.hero_atmosphere()),
            )
        };

        let text_column = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(title_gap)
            .child(
                typography(div(), role, Size::Medium, cx)
                    .id(ElementId::NamedChild(
                        Arc::new(self.id.clone()),
                        "title".into(),
                    ))
                    .text_color(text_primary)
                    .role(Role::Heading)
                    .aria_level(HERO_TITLE_LEVEL)
                    .child(self.title),
            )
            .when_some(self.subtitle, |column, subtitle| {
                let default_size = cx.global::<AppTheme>().style.default_size;
                column.child(
                    typography(div(), TypographyRole::Body, default_size, cx)
                        .text_color(text_secondary)
                        .child(subtitle),
                )
            });

        let art_slot = self
            .art
            .filter(|_| window_class != WindowClass::Compact)
            .map(|art| {
                let slot = div()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(card_radius)
                    .child(art.rounded(card_radius))
                    .map(|slot| {
                        let mut slot = slot;
                        slot.style().aspect_ratio = Some(HERO_ART_ASPECT);
                        slot
                    });
                if short {
                    slot.w(rail_cap).max_w(relative(HERO_ART_PROPORTION))
                } else {
                    slot.w(relative(HERO_ART_PROPORTION))
                }
            });

        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_w_0()
            .gap(section_gap)
            .child(text_column)
            .when_some(art_slot, |row, art| row.child(art));

        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(section_gap)
            .child(row)
            .children(self.children);

        let foreground: AnyElement = if reveal {
            let easing = ease(motion.easing_enter);
            let distance = motion.distance_medium;
            column
                .with_animation(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "first-reveal".into()),
                    Animation::new(motion.normal)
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
            column.into_any_element()
        };

        div()
            .relative()
            .w_full()
            .when_some(wash, |outer, layers| {
                outer
                    .child(div().absolute().top_0().left_0().size_full().bg(layers[0]))
                    .child(div().absolute().top_0().left_0().size_full().bg(layers[1]))
                    .child(div().absolute().top_0().left_0().size_full().bg(layers[2]))
            })
            .child(foreground)
    }
}

impl HeroHeader {
    fn reveal_eligibility(
        id: &ElementId,
        first_reveal: bool,
        variant: HeroHeaderVariant,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !first_reveal || variant != HeroHeaderVariant::Display {
            return false;
        }
        let seen_registry =
            window.use_keyed_state(ElementId::from("hero-seen-registry"), cx, |_, _| {
                HashSet::<ElementId>::new()
            });
        let seen = seen_registry.read(cx).contains(id);
        let eligible = reveal_eligible(
            seen,
            first_reveal,
            variant,
            cx.reduce_motion(),
            window.is_window_active(),
        );
        let key = ElementId::NamedChild(Arc::new(id.clone()), "reveal-latch".into());
        let latch = window.use_keyed_state(key, cx, |_, _| eligible);
        let reveal = *latch.read(cx);
        if !seen {
            let id = id.clone();
            let seen_registry = seen_registry.clone();
            window.defer(cx, move |_, cx| {
                seen_registry.update(cx, |seen, _| {
                    seen.insert(id);
                });
            });
        }
        reveal
    }
}

fn reveal_eligible(
    seen: bool,
    first_reveal: bool,
    variant: HeroHeaderVariant,
    reduced_motion: bool,
    window_active: bool,
) -> bool {
    first_reveal
        && variant == HeroHeaderVariant::Display
        && !seen
        && !reduced_motion
        && window_active
}

fn ease(curve: theme::CubicBezier) -> gpui_kit::base::motion::Easing {
    gpui_kit::base::motion::Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{HeroHeaderVariant, reveal_eligible};
    use crate::layout::{HeightClass, WindowClass};
    use gpui_kit::component::Size;
    use gpui_kit::px;
    use theme::{StyleTokens, TypographyRole};

    fn title_role(variant: HeroHeaderVariant, height: HeightClass) -> TypographyRole {
        match (height == HeightClass::Short, variant) {
            (true, HeroHeaderVariant::Display) => TypographyRole::PageTitle,
            (false, HeroHeaderVariant::Display) => TypographyRole::Display,
            (_, HeroHeaderVariant::Hero) => TypographyRole::Hero,
        }
    }

    #[test]
    fn short_height_drops_only_the_display_variant() {
        assert_eq!(WindowClass::from_width(px(1280.)), WindowClass::Regular);
        let style = StyleTokens::default();
        let short = HeightClass::from_height(px(700.));
        let regular = HeightClass::from_height(px(800.));
        assert_eq!(short, HeightClass::Short);
        assert_eq!(regular, HeightClass::Regular);
        assert_eq!(
            title_role(HeroHeaderVariant::Display, short),
            TypographyRole::PageTitle
        );
        assert_eq!(
            title_role(HeroHeaderVariant::Display, regular),
            TypographyRole::Display
        );
        assert_eq!(
            title_role(HeroHeaderVariant::Hero, short),
            TypographyRole::Hero
        );
        assert_eq!(
            title_role(HeroHeaderVariant::Hero, regular),
            TypographyRole::Hero
        );
        assert_eq!(
            style
                .typography(title_role(HeroHeaderVariant::Display, short), Size::Medium)
                .size,
            px(26.)
        );
        assert_eq!(
            style
                .typography(title_role(HeroHeaderVariant::Hero, short), Size::Medium)
                .size,
            px(40.)
        );
    }

    #[test]
    fn reveal_eligibility_survives_remount_and_skips_reduced_motion() {
        assert!(reveal_eligible(
            false,
            true,
            HeroHeaderVariant::Display,
            false,
            true
        ));
        assert!(
            !reveal_eligible(true, true, HeroHeaderVariant::Display, false, true),
            "a remount after the session set records the id skips the reveal"
        );
        assert!(!reveal_eligible(
            false,
            true,
            HeroHeaderVariant::Display,
            true,
            true
        ));
        assert!(!reveal_eligible(
            false,
            true,
            HeroHeaderVariant::Display,
            false,
            false
        ));
        assert!(!reveal_eligible(
            false,
            true,
            HeroHeaderVariant::Hero,
            false,
            true
        ));
        assert!(!reveal_eligible(
            false,
            false,
            HeroHeaderVariant::Display,
            false,
            true
        ));
    }
}
