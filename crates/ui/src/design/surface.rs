use gpui_kit::base::{Disableable, Selectable, StyledExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, StatefulInteractiveElement as _, StyleRefinement,
    Styled, TestSupportExt as _, Window, div,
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
        let shadow = match surface.shadow {
            SurfaceShadow::None => Vec::new(),
            SurfaceShadow::Elevated(elevation) => theme.shadow(elevation),
            SurfaceShadow::Floating(elevation) => theme.floating_shadow(elevation),
        };
        let padding = self.padding.unwrap_or(theme.style.space.panel_padding);
        div()
            .flex()
            .flex_col()
            .p(padding)
            .bg(surface.background)
            .rounded(surface.radius)
            .border(surface.border)
            .border_color(surface.border_color)
            .shadow(shadow)
            .children(self.children)
            .refine_style(&layout_style(self.style))
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct InteractiveSurface {
    id: ElementId,
    variant: SurfaceVariant,
    padding: Option<Pixels>,
    selected: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl InteractiveSurface {
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let surface = surface_styles(theme, self.variant);
        let shadow = match surface.shadow {
            SurfaceShadow::None => Vec::new(),
            SurfaceShadow::Elevated(elevation) => theme.shadow(elevation),
            SurfaceShadow::Floating(elevation) => theme.floating_shadow(elevation),
        };
        let selected = self.selected;
        let hover_border = if selected {
            theme.colors.accent.default
        } else {
            theme.border_strong()
        };
        let hover_shadow = theme.shadow(Elevation::Node);
        let hover_bg = theme.state_layer(surface.background, Interaction::Hover);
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
        let clickable = self.on_click.is_some();
        div()
            .id(self.id)
            .cursor_default()
            .flex()
            .flex_col()
            .p(self.padding.unwrap_or(theme.style.space.panel_padding))
            .bg(surface.background)
            .rounded(surface.radius)
            .border(border_width)
            .border_color(border_color)
            .shadow(shadow)
            .when(enabled && clickable, |element| {
                element
                    .role(Role::Button)
                    .tab_index(0)
                    .focus_visible(move |style| style.shadow(focus_ring))
                    .when(!window.last_input_was_keyboard(), |element| {
                        element.hover(move |style| {
                            style
                                .bg(hover_bg)
                                .border_color(hover_border)
                                .shadow(hover_shadow)
                        })
                    })
                    .active(move |style| style.bg(pressed))
            })
            .when_some(self.on_click.filter(|_| enabled), |element, handler| {
                element.on_click(handler)
            })
            .when(!enabled, |element| {
                element.opacity(theme.style.disabled_opacity())
            })
            .children(self.children)
            .refine_style(&layout_style(self.style))
            .test_support()
    }
}

pub(super) fn layout_style(style: StyleRefinement) -> StyleRefinement {
    StyleRefinement {
        size: style.size,
        min_size: style.min_size,
        max_size: style.max_size,
        aspect_ratio: style.aspect_ratio,
        margin: style.margin,
        align_items: style.align_items,
        align_self: style.align_self,
        align_content: style.align_content,
        justify_content: style.justify_content,
        gap: style.gap,
        flex_direction: style.flex_direction,
        flex_wrap: style.flex_wrap,
        flex_basis: style.flex_basis,
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        ..StyleRefinement::default()
    }
}

#[derive(Clone, Copy)]
enum SurfaceShadow {
    None,
    Elevated(Elevation),
    Floating(Elevation),
}

struct SurfaceStyles {
    background: Hsla,
    border: Pixels,
    border_color: Hsla,
    radius: Pixels,
    shadow: SurfaceShadow,
}

fn surface_styles(theme: &AppTheme, variant: SurfaceVariant) -> SurfaceStyles {
    let colors = &theme.colors;
    match variant {
        SurfaceVariant::Card => SurfaceStyles {
            background: colors.surface.panel,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.card,
            shadow: SurfaceShadow::None,
        },
        SurfaceVariant::Inset => SurfaceStyles {
            background: colors.surface.sunken,
            border: Pixels::ZERO,
            border_color: colors.border.subtle,
            radius: theme.style.radius.md,
            shadow: SurfaceShadow::None,
        },
        SurfaceVariant::Raised => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.md,
            shadow: SurfaceShadow::Elevated(Elevation::Control),
        },
        SurfaceVariant::Floating => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.md,
            shadow: SurfaceShadow::Floating(Elevation::Popover),
        },
        SurfaceVariant::Overlay => SurfaceStyles {
            background: colors.surface.raised,
            border: theme.style.border.width,
            border_color: colors.border.default,
            radius: theme.style.radius.overlay,
            shadow: SurfaceShadow::Floating(Elevation::Overlay),
        },
    }
}
