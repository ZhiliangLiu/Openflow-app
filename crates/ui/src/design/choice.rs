use std::rc::Rc;

use gpui_kit::component::{Disableable, Icon, Selectable, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Toggled, Window, div, px,
};
use theme::{
    AppTheme, Elevation, FocusRingPlacement, Interaction, StyleTheme, StyleTokens, TypographyRole,
};

use super::{focusable_row, typography};

const CHECK_ICON_PATH: &str = "icons/check.svg";

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct ChoiceCard {
    id: ElementId,
    label: SharedString,
    preview: Option<AnyElement>,
    selected: bool,
    disabled: bool,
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
            on_click: None,
        }
    }

    pub fn preview(mut self, preview: impl IntoElement) -> Self {
        self.preview = Some(preview.into_any_element());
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
        let background = theme.colors.surface.panel;
        let border_width = if self.selected {
            theme.style.focus_ring_width()
        } else {
            theme.style.border.width
        };
        let border_color = if self.selected {
            theme.colors.accent.default
        } else {
            theme.colors.border.default
        };
        let mut card = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2p5()
            .bg(background)
            .rounded(theme.style.radius.card)
            .border(border_width)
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
        card = card.child(
            typography(div(), TypographyRole::Control, size, cx)
                .text_color(theme.colors.text.primary)
                .child(self.label),
        );
        if self.selected {
            card = card.child(
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .size_4()
                    .rounded_full()
                    .bg(theme.colors.accent.default)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::default()
                            .path(CHECK_ICON_PATH)
                            .with_size(Size::XSmall)
                            .text_color(theme.colors.text.on_accent),
                    ),
            );
        }
        card
    }
}

#[derive(IntoElement)]
pub struct ColorSwatch {
    id: ElementId,
    color: Hsla,
    label: SharedString,
    selected: bool,
    disabled: bool,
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
            on_click: None,
        }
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
            .tab_stop(!self.disabled);
        let theme = cx.global::<AppTheme>();
        let ring = if self.selected {
            theme.colors.text.primary
        } else {
            theme.colors.border.default.alpha(0.)
        };
        let mut swatch = div()
            .id(self.id.clone())
            .test_support()
            .track_focus(&focus)
            .size(px(20.))
            .rounded_full()
            .border(theme.style.focus_ring_width())
            .border_color(ring)
            .p_0p5()
            .tab_stop(!self.disabled)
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
        if self.disabled {
            swatch = swatch.opacity(theme.style.disabled_opacity());
        } else {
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
}

impl ThemePreview {
    pub fn new(theme: &AppTheme) -> Self {
        Self {
            theme: theme.clone(),
        }
    }

    pub fn style(mut self, style: StyleTheme) -> Self {
        self.theme.style = StyleTokens::for_style(style).clone();
        self.theme.style_theme = style;
        self
    }
}

impl RenderOnce for ThemePreview {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let theme = self.theme;
        let bar = theme.colors.text.muted;
        div()
            .w(px(120.))
            .h(px(80.))
            .flex()
            .rounded(theme.style.radius.card)
            .bg(theme.colors.surface.canvas)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(26.))
                    .h_full()
                    .gap_1()
                    .p_1p5()
                    .bg(theme.colors.surface.panel)
                    .children([
                        div().h(px(3.)).w_full().rounded_full().bg(bar),
                        div().h(px(3.)).w(px(12.)).rounded_full().bg(bar),
                        div().h(px(3.)).w_full().rounded_full().bg(bar),
                    ]),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap_1p5()
                    .p_1p5()
                    .child(
                        div()
                            .flex_1()
                            .rounded(theme.style.radius.sm)
                            .border(theme.style.border.control_width)
                            .border_color(theme.colors.border.default)
                            .bg(theme.colors.surface.raised)
                            .shadow(theme.shadow(Elevation::Control)),
                    )
                    .child(
                        div()
                            .h(px(10.))
                            .w(px(42.))
                            .rounded(theme.style.radius.xs)
                            .bg(theme.colors.accent.default),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::ChoiceCard;
    use gpui_kit::component::Selectable as _;

    #[test]
    fn a_choice_card_is_selected_only_when_asked() {
        let card = ChoiceCard::new("appearance", "System");
        assert!(!card.is_selected());
        assert!(card.selected(true).is_selected());
    }
}
