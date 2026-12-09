use std::rc::Rc;

use gpui_kit::base::{Disableable, Selectable, StyledExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, StatefulInteractiveElement as _, StyleRefinement,
    Styled, Window, div,
};
use theme::{AppTheme, Elevation, FocusRingPlacement, Interaction};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceVariant {
    #[default]
    Card,
    Inset,
    Raised,
    Floating,
    Overlay,
}

#[derive(IntoElement)]
pub struct Surface {
    variant: SurfaceVariant,
    padding: Option<Pixels>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Surface {
    pub fn new() -> Self {
        Self {
            variant: SurfaceVariant::default(),
            padding: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn variant(mut self, variant: SurfaceVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = Some(padding);
        self
    }

    pub fn interactive(self, id: impl Into<ElementId>) -> InteractiveSurface {
        InteractiveSurface {
            id: id.into(),
            variant: self.variant,
            padding: self.padding,
            selected: false,
            disabled: false,
            on_click: None,
            style: self.style,
            children: self.children,
        }
    }
}

impl Default for Surface {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Surface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Surface {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for Surface {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let surface = surface_styles(theme, self.variant);
        let padding = self.padding.unwrap_or(theme.style.space.panel_padding);
        div()
            .flex()
            .flex_col()
            .p(padding)
            .bg(surface.background)
            .rounded(surface.radius)
            .border(surface.border)
            .border_color(surface.border_color)
            .when(!surface.shadow.is_empty(), |element| {
                element.shadow(surface.shadow)
            })
            .children(self.children)
            .refine_style(&self.style)
    }
}

#[derive(IntoElement)]
pub struct InteractiveSurface {
    id: ElementId,
    variant: SurfaceVariant,
    padding: Option<Pixels>,
    selected: bool,
    disabled: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl InteractiveSurface {
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Selectable for InteractiveSurface {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Disableable for InteractiveSurface {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for InteractiveSurface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for InteractiveSurface {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for InteractiveSurface {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let surface = surface_styles(theme, self.variant);
        let selected = self.selected;
        let hover_border = if selected {
            theme.colors.accent.default
        } else {
            theme.border_strong()
        };
        let hover_shadow = theme.shadow(Elevation::Node);
        let pressed = theme.state_layer(surface.background, Interaction::Pressed);
        let focus_ring = theme.focus_ring(FocusRingPlacement::Outset, surface.background);
        let border_width = if selected {
            theme.style.focus_ring_width()
        } else {
            surface.border
        };
        let border_color = if selected {
            theme.colors.accent.default
        } else {
            surface.border_color
        };
        let enabled = !self.disabled;
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .p(self.padding.unwrap_or(theme.style.space.panel_padding))
            .bg(surface.background)
            .rounded(surface.radius)
            .border(border_width)
            .border_color(border_color)
            .when(!surface.shadow.is_empty(), |element| {
                element.shadow(surface.shadow)
            })
            .when(enabled, |element| {
                element
                    .tab_index(0)
                    .focus_visible(move |style| style.shadow(focus_ring.clone()))
                    .hover(move |style| {
                        style
                            .border_color(hover_border)
                            .shadow(hover_shadow.clone())
                    })
                    .active(move |style| style.bg(pressed))
            })
            .when_some(self.on_click.filter(|_| enabled), |element, handler| {
                element.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when(!enabled, |element| {
                element.opacity(theme.style.disabled_opacity())
            })
            .children(self.children)
            .refine_style(&self.style)
    }
}

struct SurfaceStyles {
    background: Hsla,
    border: Pixels,
    border_color: Hsla,
    radius: Pixels,
    shadow: Vec<BoxShadow>,
}

fn surface_styles(theme: &AppTheme, variant: SurfaceVariant) -> SurfaceStyles {
    let colors = &theme.colors;
    match variant {
        SurfaceVariant::Card => SurfaceStyles {
            background: colors.surface.panel,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.card,
            shadow: Vec::new(),
        },
        SurfaceVariant::Inset => SurfaceStyles {
            background: colors.surface.sunken,
            border: Pixels::ZERO,
            border_color: colors.border.subtle,
            radius: theme.style.radius.md,
            shadow: Vec::new(),
        },
        SurfaceVariant::Raised => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.md,
            shadow: theme.shadow(Elevation::Control),
        },
        SurfaceVariant::Floating => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.md,
            shadow: theme.floating_shadow(Elevation::Popover),
        },
        SurfaceVariant::Overlay => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.overlay,
            shadow: theme.floating_shadow(Elevation::Overlay),
        },
    }
}
