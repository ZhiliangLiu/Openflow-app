use std::rc::Rc;

use gpui_kit::base::h_flex;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Toggled, Window, div, px,
};
use theme::{
    AppTheme, Elevation, FocusRingPlacement, Interaction, StyleTheme, StyleTokens, TypographyRole,
};

use crate::design::icons::{Concept, concept};

use super::{focusable_row, typography};

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct ChoiceCard {
    id: ElementId,
    label: SharedString,
    preview: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    fill_width: bool,
    on_click: Option<Rc<ClickHandler>>,
}

impl ChoiceCard {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            preview: None,
            selected: false,
            disabled: false,
            fill_width: false,
            on_click: None,
        }
    }

    pub fn preview(mut self, preview: impl IntoElement) -> Self {
        self.preview = Some(preview.into_any_element());
        self
    }

    pub fn fill_width(mut self, fill_width: bool) -> Self {
        self.fill_width = fill_width;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Disableable for ChoiceCard {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for ChoiceCard {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ChoiceCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let background = if self.selected {
            theme.colors.accent.subtle
        } else {
            theme.colors.surface.sunken
        };
        let border_color = if self.selected {
            theme.colors.accent.default
        } else {
            theme.border_hairline()
        };
        let label_color = if self.selected {
            theme.colors.accent.text
        } else {
            theme.colors.text.primary
        };
        let label_weight = if self.selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        };
        let mut card = div()
            .id(self.id.clone())
            .flex()
            .flex_col()
            .gap(theme.style.space.control_gap)
            .p(theme.style.space.control_padding_x)
            .when(self.fill_width, |card| card.w_full())
            .bg(background)
            .rounded(theme.style.radius.card)
            .border(theme.style.border.width)
            .border_color(border_color)
            .role(Role::RadioButton)
            .aria_label(self.label.clone())
            .aria_toggled(if self.selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .cursor_default();
        if self.disabled {
            card = card.opacity(theme.style.disabled_opacity());
        } else {
            let handler = self.on_click;
            card = focusable_row(card, self.label.clone(), cx)
                .role(Role::RadioButton)
                .on_click(move |event, window, cx| {
                    if let Some(handler) = handler.as_ref() {
                        handler.as_ref()(event, window, cx);
                    }
                });
            if !self.selected {
                card = card.hover(|style| style.border_color(theme.border_strong()));
            }
            card =
                card.active(|style| style.bg(theme.state_layer(background, Interaction::Pressed)));
        }
        if let Some(preview) = self.preview {
            card = card.child(preview);
        }
        card.child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(
                    typography(div().min_w_0(), TypographyRole::Control, size, cx)
                        .font_weight(label_weight)
                        .text_color(label_color)
                        .child(self.label),
                )
                .when(self.selected, |row| {
                    row.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .size(theme.style.size_metrics(size).icon)
                            .rounded_full()
                            .bg(theme.colors.accent.default)
                            .child(
                                Icon::new(concept(Concept::Copied))
                                    .with_size(Size::XSmall)
                                    .text_color(theme.colors.text.on_accent),
                            ),
                    )
                }),
        )
    }
}

#[derive(IntoElement)]
pub struct ColorSwatch {
    id: ElementId,
    color: Hsla,
    label: SharedString,
    selected: bool,
    disabled: bool,
    preview_only: bool,
    on_click: Option<Rc<ClickHandler>>,
}

impl ColorSwatch {
    pub fn new(id: impl Into<ElementId>, color: Hsla, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            color,
            label: label.into(),
            selected: false,
            disabled: false,
            preview_only: false,
            on_click: None,
        }
    }

    pub fn preview_only(mut self, preview_only: bool) -> Self {
        self.preview_only = preview_only;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Disableable for ColorSwatch {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for ColorSwatch {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(
                ElementId::Name(format!("{}-focus", self.id).into()),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone()
            .tab_stop(!self.disabled && !self.preview_only);
        let theme = cx.global::<AppTheme>();
        let border_width = if self.preview_only {
            theme.style.border.width
        } else {
            theme.style.focus_ring_width()
        };
        let border_color = if self.selected {
            theme.colors.text.primary
        } else if self.preview_only {
            theme.colors.border.default
        } else {
            theme.colors.border.default.alpha(0.)
        };
        let mut swatch = div()
            .id(self.id.clone())
            .test_support()
            .track_focus(&focus)
            .size(px(20.))
            .rounded_full()
            .border(border_width)
            .border_color(border_color)
            .p_0p5()
            .tab_stop(!self.disabled && !self.preview_only)
            .role(Role::RadioButton)
            .aria_label(self.label.clone())
            .aria_toggled(if self.selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .cursor_default()
            .focus_visible(|style| {
                style.shadow(
                    theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel),
                )
            });
        if self.disabled && !self.preview_only {
            swatch = swatch.opacity(theme.style.disabled_opacity());
        } else if !self.preview_only {
            let handler = self.on_click;
            swatch = swatch
                .on_click(move |event, window, cx| {
                    if let Some(handler) = handler.as_ref() {
                        handler.as_ref()(event, window, cx);
                    }
                })
                .when(!self.selected, |swatch| {
                    swatch.hover(|style| style.border_color(theme.colors.border.default))
                });
        }
        swatch.child(div().size_full().rounded_full().bg(self.color))
    }
}

#[derive(IntoElement)]
pub struct ThemePreview {
    theme: AppTheme,
    split_dark: Option<AppTheme>,
}

impl ThemePreview {
    pub fn new(theme: &AppTheme) -> Self {
        Self {
            theme: theme.clone(),
            split_dark: None,
        }
    }

    pub fn split(light: &AppTheme, dark: &AppTheme) -> Self {
        Self {
            theme: light.clone(),
            split_dark: Some(dark.clone()),
        }
    }

    pub fn style(mut self, style: StyleTheme) -> Self {
        self.theme.style = StyleTokens::for_style(style).clone();
        self.theme.style_theme = style;
        if let Some(dark) = self.split_dark.as_mut() {
            dark.style = StyleTokens::for_style(style).clone();
            dark.style_theme = style;
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn is_split(&self) -> bool {
        self.split_dark.is_some()
    }
}

impl RenderOnce for ThemePreview {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let ThemePreview { theme, split_dark } = self;
        let mut preview = div()
            .w_full()
            .min_w(px(116.))
            .h(px(64.))
            .flex()
            .rounded(theme.style.radius.card)
            .bg(theme.colors.surface.canvas)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .overflow_hidden();
        match split_dark {
            Some(dark) => {
                preview = preview
                    .child(theme_preview_pane(&theme))
                    .child(
                        div()
                            .w(theme.style.border.width)
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme.colors.border.default),
                    )
                    .child(theme_preview_pane(&dark));
            }
            None => preview = preview.child(theme_preview_pane(&theme)),
        }
        preview
    }
}

fn theme_preview_pane(theme: &AppTheme) -> Div {
    let tactile = theme.style_theme == StyleTheme::Tactile;
    let sidebar = div()
        .flex()
        .flex_col()
        .w(px(26.))
        .h_full()
        .flex_shrink_0()
        .gap_1()
        .p_1()
        .bg(theme.colors.surface.panel)
        .border_r(theme.style.border.width)
        .border_color(theme.colors.border.default)
        .child(
            div()
                .h(px(3.))
                .w_full()
                .rounded_full()
                .bg(theme.colors.accent.default),
        )
        .child(
            div()
                .h(px(3.))
                .w(px(12.))
                .rounded_full()
                .bg(theme.colors.text.muted),
        )
        .child(
            div()
                .h(px(3.))
                .w_full()
                .rounded_full()
                .bg(theme.colors.text.muted),
        );
    let canvas = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap(theme.style.space.control_gap)
        .p(if tactile {
            theme.style.space.panel_inset
        } else {
            theme.style.space.control_gap
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .rounded(if tactile {
                    theme.style.radius.md
                } else {
                    theme.style.radius.xs
                })
                .border(theme.style.border.control_width)
                .border_color(theme.colors.border.default)
                .bg(theme.colors.surface.raised)
                .when(tactile, |card| {
                    card.shadow(theme.shadow(Elevation::Control))
                }),
        )
        .child(
            div()
                .h(px(10.))
                .when(tactile, |button| {
                    button.w_full().rounded(theme.style.radius.full)
                })
                .when(!tactile, |button| {
                    button.w(px(42.)).rounded(theme.style.radius.xs)
                })
                .bg(theme.colors.accent.default),
        );
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(sidebar)
        .child(canvas)
}

#[cfg(test)]
mod tests {
    use super::{ChoiceCard, ColorSwatch, ThemePreview};
    use gpui_kit::component::Selectable as _;
    use theme::{AppearanceMode, ResolvedMode, ThemePreference, ThemeRegistry};

    #[test]
    fn a_choice_card_is_selected_only_when_asked() {
        let card = ChoiceCard::new("appearance", "System");
        assert!(!card.is_selected());
        assert!(card.selected(true).is_selected());
    }

    #[test]
    fn a_choice_card_fills_its_slot_only_when_asked() {
        let card = ChoiceCard::new("appearance", "System");
        assert!(!card.fill_width);
        assert!(card.fill_width(true).fill_width);
    }

    #[test]
    fn a_preview_only_swatch_skips_interaction_styling() {
        let swatch = ColorSwatch::new("accent", gpui_kit::black(), "Accent");
        assert!(!swatch.preview_only);
        let preview = swatch.preview_only(true);
        assert!(preview.preview_only);
        assert!(!preview.disabled);
    }

    #[test]
    fn a_split_preview_keeps_both_modes() {
        let registry = ThemeRegistry::with_builtins();
        let mut light_preference = ThemePreference::default();
        light_preference.appearance = AppearanceMode::Light;
        let light = registry.resolve(&light_preference, Some(ResolvedMode::Light));
        let mut dark_preference = ThemePreference::default();
        dark_preference.appearance = AppearanceMode::Dark;
        let dark = registry.resolve(&dark_preference, Some(ResolvedMode::Light));
        assert!(!ThemePreview::new(&light).is_split());
        assert!(ThemePreview::split(&light, &dark).is_split());
    }
}
