use gpui_kit::base::{Disableable, Selectable, StyledExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement, Overflow,
    ParentElement, Pixels, PointRefinement, RenderOnce, Role, StatefulInteractiveElement as _,
    StyleRefinement, Styled, TestSupportExt as _, Window, div,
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
        let clips = clips_surface_content(padding, &self.style);
        let style = self.style;
        if clips {
            let outer = div()
                .bg(surface.background)
                .rounded(surface.radius)
                .border(surface.border)
                .border_color(surface.border_color)
                .shadow(shadow)
                .refine_style(&outer_layout_style(style.clone()));
            #[cfg(test)]
            let outer = outer.debug_selector(|| "surface-outer".into());
            let inner = div()
                .flex()
                .flex_col()
                .size_full()
                .min_w_0()
                .min_h_0()
                .rounded(inner_radius(surface.radius, surface.border))
                .overflow_hidden()
                .p(padding)
                .children(self.children)
                .refine_style(&inner_layout_style(style));
            #[cfg(test)]
            let inner = inner.debug_selector(|| "surface-inner".into());
            outer.child(inner)
        } else {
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
                .refine_style(&layout_style(style))
        }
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
        let padding = self.padding.unwrap_or(theme.style.space.panel_padding);
        let inner_padding = selected_padding(theme, padding, selected, surface.border);
        let clips = clips_surface_content(padding, &self.style);
        let style = self.style;
        if clips {
            let outer = div()
                .id(self.id)
                .cursor_default()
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
                        .active(move |style| style.bg(pressed).shadow_none())
                })
                .when_some(self.on_click.filter(|_| enabled), |element, handler| {
                    element.on_click(handler)
                })
                .when(!enabled, |element| {
                    element.opacity(theme.style.disabled_opacity())
                })
                .refine_style(&outer_layout_style(style.clone()));
            let inner = div()
                .flex()
                .flex_col()
                .size_full()
                .min_w_0()
                .min_h_0()
                .rounded(inner_radius(surface.radius, border_width))
                .overflow_hidden()
                .p(inner_padding)
                .children(self.children)
                .refine_style(&inner_layout_style(style));
            outer.child(inner).test_support()
        } else {
            div()
                .id(self.id)
                .cursor_default()
                .flex()
                .flex_col()
                .p(inner_padding)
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
                        .active(move |style| style.bg(pressed).shadow_none())
                })
                .when_some(self.on_click.filter(|_| enabled), |element, handler| {
                    element.on_click(handler)
                })
                .when(!enabled, |element| {
                    element.opacity(theme.style.disabled_opacity())
                })
                .children(self.children)
                .refine_style(&layout_style(style))
                .test_support()
        }
    }
}

pub(super) fn inner_radius(outer: Pixels, border: Pixels) -> Pixels {
    (outer - border).max(Pixels::ZERO)
}

fn selected_padding(theme: &AppTheme, padding: Pixels, selected: bool, border: Pixels) -> Pixels {
    if selected {
        let delta = theme.style.focus_ring_width() - border;
        (padding - delta).max(Pixels::ZERO)
    } else {
        padding
    }
}

pub(crate) fn layout_style(style: StyleRefinement) -> StyleRefinement {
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
        overflow: style.overflow,
        flex_direction: style.flex_direction,
        flex_wrap: style.flex_wrap,
        flex_basis: style.flex_basis,
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        ..StyleRefinement::default()
    }
}

fn outer_layout_style(style: StyleRefinement) -> StyleRefinement {
    StyleRefinement {
        size: style.size,
        min_size: style.min_size,
        max_size: style.max_size,
        aspect_ratio: style.aspect_ratio,
        margin: style.margin,
        align_self: style.align_self,
        flex_basis: style.flex_basis,
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        ..StyleRefinement::default()
    }
}

fn inner_layout_style(style: StyleRefinement) -> StyleRefinement {
    StyleRefinement {
        align_items: style.align_items,
        align_content: style.align_content,
        justify_content: style.justify_content,
        gap: style.gap,
        overflow: style.overflow,
        flex_direction: style.flex_direction,
        flex_wrap: style.flex_wrap,
        ..StyleRefinement::default()
    }
}

fn clips_surface_content(padding: Pixels, style: &StyleRefinement) -> bool {
    padding == Pixels::ZERO || clips_overflow(&style.overflow)
}

fn clips_overflow(overflow: &PointRefinement<Overflow>) -> bool {
    overflow.x == Some(Overflow::Hidden) || overflow.y == Some(Overflow::Hidden)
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

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{
        Surface, SurfaceShadow, SurfaceVariant, clips_surface_content, inner_layout_style,
        inner_radius, layout_style, outer_layout_style, selected_padding, surface_styles,
    };
    use gpui_kit::component::v_flex;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, IntoElement, Overflow, ParentElement as _, Pixels, PointRefinement, Render,
        StyleRefinement, Styled as _, TestAppContext, Window, div, px,
    };
    use theme::{AppTheme, Elevation, ThemePreference, ThemeRegistry};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct SurfaceHost;

    impl Render for SurfaceHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex().size_full().p(px(24.)).child(
                Surface::new()
                    .variant(SurfaceVariant::Overlay)
                    .padding(Pixels::ZERO)
                    .w_full()
                    .h(px(120.))
                    .child(div().w_full().h(px(40.))),
            )
        }
    }

    #[test]
    fn clipped_surfaces_are_detected_from_padding_or_overflow() {
        assert!(clips_surface_content(
            Pixels::ZERO,
            &StyleRefinement::default()
        ));
        assert!(!clips_surface_content(px(12.), &StyleRefinement::default()));
        assert!(clips_surface_content(
            px(12.),
            &StyleRefinement::default().overflow_hidden()
        ));
        assert!(clips_surface_content(
            px(12.),
            &StyleRefinement::default().overflow_x_hidden()
        ));
    }

    #[test]
    fn inner_radius_clamps_when_the_border_exceeds_the_outer_radius() {
        assert_eq!(inner_radius(px(8.), px(1.)), px(7.));
        assert_eq!(inner_radius(px(1.), px(2.)), Pixels::ZERO);
    }

    #[test]
    fn interactive_selection_compensates_padding_for_the_border_growth() {
        let theme = theme();
        let padding = px(16.);
        let border = theme.style.border.width;
        let selected = selected_padding(&theme, padding, true, border);
        assert_eq!(selected + theme.style.focus_ring_width(), padding + border);
        assert_eq!(selected_padding(&theme, padding, false, border), padding);
        assert_eq!(selected_padding(&theme, px(1.), true, Pixels::ZERO), Pixels::ZERO);
    }

    #[test]
    fn layout_style_preserves_overflow() {
        let refined = layout_style(StyleRefinement::default().overflow_hidden());
        assert_eq!(
            refined.overflow,
            PointRefinement {
                x: Some(Overflow::Hidden),
                y: Some(Overflow::Hidden)
            }
        );
    }

    #[test]
    fn overlay_zero_padding_keeps_its_shadow_on_the_outer_layer() {
        let theme = theme();
        let surface = surface_styles(&theme, SurfaceVariant::Overlay);
        assert!(matches!(
            surface.shadow,
            SurfaceShadow::Floating(Elevation::Overlay)
        ));
        assert_eq!(surface.radius, theme.style.radius.overlay);
        let style = StyleRefinement::default().overflow_hidden();
        let outer = outer_layout_style(style.clone());
        let inner = inner_layout_style(style);
        assert_eq!(outer.overflow, PointRefinement { x: None, y: None });
        assert_eq!(
            inner.overflow,
            PointRefinement {
                x: Some(Overflow::Hidden),
                y: Some(Overflow::Hidden)
            }
        );
    }

    #[gpui_kit::test]
    fn overlay_zero_padding_clips_inside_the_shadowed_layer(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let surface = surface_styles(&theme(), SurfaceVariant::Overlay);
        let (_, window) = cx.add_window_view(|_, _| SurfaceHost);
        window.update(|window, cx| window.render_frame(cx));
        let outer = window.debug_bounds("surface-outer");
        let inner = window.debug_bounds("surface-inner");
        assert!(outer.is_some(), "outer surface layer");
        assert!(inner.is_some(), "inner clipped layer");
        if let (Some(outer), Some(inner)) = (outer, inner) {
            assert_eq!(inner.origin.x, outer.origin.x + surface.border);
            assert_eq!(inner.origin.y, outer.origin.y + surface.border);
            assert_eq!(inner.size.width, outer.size.width - surface.border * 2.);
            assert_eq!(inner.size.height, outer.size.height - surface.border * 2.);
        }
    }
}
