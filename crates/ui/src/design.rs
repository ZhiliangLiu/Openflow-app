use gpui_kit::base::{LogicalStyledExt as _, Switch};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, Dialog, DialogFooter, DialogTitle};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem};
use gpui_kit::component::tab::Tab;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, FocusableExt as _, Icon, Sizable as _, Size, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, App, BoxShadow, Div, ElementId, FocusHandle, InteractiveElement as _,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    point, px,
};
use theme::{AppTheme, Elevation, StyleTokens, TypographyRole};

pub fn action_button(id: impl Into<ElementId>, enabled: bool, cx: &App) -> Button {
    let theme = cx.global::<AppTheme>();
    button_state(Button::new(id), enabled, false, cx)
        .with_size(theme.style.default_size)
        .font_weight(
            theme
                .style
                .typography(TypographyRole::Button, theme.style.default_size)
                .weight,
        )
}

pub fn button_state(button: Button, enabled: bool, loading: bool, cx: &App) -> Button {
    let theme = cx.global::<AppTheme>();
    let button = button
        .disabled(!enabled)
        .loading(loading)
        .focus_ring(false)
        .focus_visible(|style| {
            if enabled && !loading {
                style.shadow(vec![focus_ring(theme, false)])
            } else {
                style
            }
        })
        .opacity(if enabled {
            1.
        } else {
            theme.style.disabled_opacity()
        });
    clickable(button, enabled && !loading)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    label: impl Into<SharedString>,
    enabled: bool,
    cx: &App,
) -> Button {
    let label = label.into();
    action_button(id, enabled, cx)
        .ghost()
        .icon(icon.into())
        .accessibility_label(label.clone())
        .tooltip(label)
}

pub fn link_button(id: impl Into<ElementId>, enabled: bool, cx: &App) -> Button {
    action_button(id, enabled, cx).with_variant(ButtonVariant::Link)
}

pub fn menu_item(label: impl Into<SharedString>, enabled: bool, cx: &App) -> PopupMenuItem {
    menu_row(label.into(), enabled, false, None, cx)
}

pub fn danger_menu_item(label: impl Into<SharedString>, enabled: bool, cx: &App) -> PopupMenuItem {
    menu_row(label.into(), enabled, true, None, cx)
}

pub fn menu_action_item(
    label: impl Into<SharedString>,
    enabled: bool,
    action: Box<dyn Action>,
    context: Option<FocusHandle>,
    cx: &App,
) -> PopupMenuItem {
    menu_row(
        label.into(),
        enabled,
        false,
        Some((action.boxed_clone(), context)),
        cx,
    )
    .action(action)
}

fn menu_row(
    label: SharedString,
    enabled: bool,
    danger: bool,
    shortcut: Option<(Box<dyn Action>, Option<FocusHandle>)>,
    cx: &App,
) -> PopupMenuItem {
    let size = cx.global::<AppTheme>().style.default_size;
    let name = label.clone();
    PopupMenuItem::element(move |window, cx| {
        let theme = cx.global::<AppTheme>();
        let metrics = theme.style.size_metrics(size);
        let key = shortcut.as_ref().and_then(|(action, context)| {
            context
                .as_ref()
                .and_then(|context| Kbd::binding_for_action_in(action.as_ref(), context, window))
                .or_else(|| Kbd::global_binding_for_action(action.as_ref(), window))
        });

        let colors = &theme.colors;
        clickable(h_flex().id("content"), enabled)
            .flex_1()
            .min_w_0()
            .min_h(scaled(metrics.list_row_height, cx))
            .mx_neg_2()
            .px_2()
            .justify_between()
            .gap(metrics.gap)
            .rounded(theme.style.radius.sm)
            .when(enabled, |row| {
                row.hover(|style| style.bg(colors.surface.raised.blend(colors.state.hover)))
                    .active(|style| style.bg(colors.surface.raised.blend(colors.state.pressed)))
            })
            .child(
                typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                    .when(danger, |label| label.text_color(theme.colors.status.danger))
                    .child(name.clone()),
            )
            .when_some(key, |row, key| {
                row.child(
                    typography(key, TypographyRole::Shortcut, size, cx)
                        .text_color(theme.colors.text.muted)
                        .flex_shrink_0()
                        .p_0()
                        .border_0()
                        .bg(theme.colors.surface.raised.alpha(0.)),
                )
            })
            .when(!enabled, |row| row.opacity(theme.style.disabled_opacity()))
    })
    .accessibility_label(label)
    .disabled(!enabled)
}

pub fn input_style(
    input: Input,
    size: Size,
    enabled: bool,
    focused: bool,
    invalid: bool,
    cx: &App,
) -> Input {
    field_style(
        input.with_size(size).disabled(!enabled).bordered(false),
        size,
        enabled,
        focused,
        invalid,
        cx,
    )
    .when(!matches!(size, Size::Size(_)), |input| {
        input_dimensions(input, size, cx)
    })
}

pub fn textarea_style(
    input: Textarea,
    enabled: bool,
    focused: bool,
    invalid: bool,
    cx: &App,
) -> Textarea {
    let style = &cx.global::<AppTheme>().style;
    field_style(
        input
            .with_size(style.default_size)
            .disabled(!enabled)
            .bordered(false),
        style.default_size,
        enabled,
        focused,
        invalid,
        cx,
    )
    .px(scaled(style.space.control_padding_x, cx))
    .py(scaled(style.size_metrics(Size::Small).input_padding_x, cx))
    .line_height(scaled(
        style
            .typography(TypographyRole::Multiline, style.default_size)
            .line_height,
        cx,
    ))
}

pub fn select_style<D>(select: Select<D>, size: Size, enabled: bool, cx: &App) -> Select<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    clickable(
        field_style(
            select.with_size(size).disabled(!enabled),
            size,
            enabled,
            false,
            false,
            cx,
        )
        .when(!matches!(size, Size::Size(_)), |select| {
            input_dimensions(select, size, cx)
        }),
        enabled,
    )
}

fn input_dimensions<T: Styled>(input: T, size: Size, cx: &App) -> T {
    let metrics = cx.global::<AppTheme>().style.size_metrics(size);
    input
        .h(scaled(metrics.input_height, cx))
        .px(scaled(metrics.input_padding_x, cx))
}

pub fn tab_style(tab: Tab, size: Size, enabled: bool, cx: &App) -> Tab {
    let theme = cx.global::<AppTheme>();
    clickable(tab.with_size(size).disabled(!enabled), enabled)
        .when(enabled, |tab| {
            tab.active(|style| style.bg(theme.colors.state.pressed))
        })
        .when(!enabled, |tab| tab.opacity(theme.style.disabled_opacity()))
}

pub fn list_row(id: impl Into<ElementId>, enabled: bool, selected: bool, cx: &App) -> ListItem {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let metrics = theme.style.size_metrics(size);
    let item = ListItem::new(id)
        .disabled(!enabled)
        .selected(selected)
        .min_h(scaled(metrics.list_row_height, cx))
        .py_0()
        .px(theme.style.space.control_padding_x)
        .rounded(theme.style.radius.sm)
        .when(enabled, |item| {
            item.active(|style| style.bg(theme.colors.state.pressed))
                .focus_visible(|style| style.shadow(vec![focus_ring(theme, true)]))
                .when(selected, |item| item.text_color(theme.colors.accent.text))
        })
        .when(!enabled, |item| {
            item.opacity(theme.style.disabled_opacity())
        });
    clickable(typography(item, TypographyRole::Control, size, cx), enabled)
}

pub fn clickable<T: Styled>(control: T, enabled: bool) -> T {
    if enabled {
        control.cursor_pointer()
    } else {
        control.cursor_default()
    }
}

pub fn selection_switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    size: Size,
    enabled: bool,
    checked: bool,
    cx: &App,
) -> Switch {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.size_metrics(size);
    let surface = if checked {
        theme.colors.accent.default
    } else {
        theme.colors.state.pressed
    };
    let thumb = if checked {
        theme.colors.text.on_accent
    } else {
        theme.colors.surface.raised
    };
    let inset = px(2.);
    let track_height = scaled(metrics.switch_height, cx);
    let track_width = scaled(metrics.switch_width, cx);

    clickable(Switch::new(id), enabled)
        .checked(checked)
        .disabled(!enabled)
        .accessibility_label(label)
        .flex_shrink_0()
        .w(track_width)
        .h(track_height)
        .p(inset)
        .rounded(theme.style.radius.full)
        .bg(surface)
        .flex()
        .flex_row_dir(cx)
        .items_center()
        .when(checked, |switch| switch.justify_end())
        .when(enabled, |switch| {
            switch
                .hover(|style| style.bg(surface.blend(theme.colors.state.hover)))
                .active(|style| style.bg(surface.blend(theme.colors.state.pressed)))
                .focus_visible(|style| style.shadow(vec![focus_ring(theme, false)]))
        })
        .when(!enabled, |switch| {
            switch.opacity(theme.style.disabled_opacity())
        })
        .child(
            div()
                .size(track_height - inset * 2.)
                .rounded(theme.style.radius.full)
                .bg(thumb),
        )
}

pub fn dialog_style(dialog: Dialog, preferred_width: Pixels, cx: &App) -> Dialog {
    let theme = cx.global::<AppTheme>();
    raised_surface(dialog.width(preferred_width), cx).p(theme.style.space.panel_padding)
}

pub fn alert_dialog_style(dialog: AlertDialog, preferred_width: Pixels, cx: &App) -> AlertDialog {
    raised_surface(dialog.width(preferred_width), cx)
        .p(px(20.))
        .gap(cx.global::<AppTheme>().style.space.section_gap)
}

pub fn dialog_width(preferred_width: Pixels, window: &Window) -> Pixels {
    let width = window.viewport_size().width;
    let margin = px(24.).min(width / 8.);
    preferred_width.min(width - margin * 2.)
}

pub fn dialog_title(title: DialogTitle, role: TypographyRole, cx: &App) -> DialogTitle {
    typography(title, role, cx.global::<AppTheme>().style.default_size, cx)
}

pub fn dialog_footer(footer: DialogFooter, cx: &App) -> DialogFooter {
    let theme = cx.global::<AppTheme>();
    footer
        .mx(-theme.style.space.panel_padding)
        .mb(-theme.style.space.panel_padding)
        .flex_wrap()
        .justify_end()
        .gap_2()
        .py_3()
        .px_4()
        .border_t(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
        .bg(theme.colors.surface.sunken)
}

pub fn notification_style(notification: Notification, cx: &App) -> Notification {
    let size = cx.global::<AppTheme>().style.default_size;
    typography(
        raised_surface(notification, cx).px_3p5().py_3(),
        TypographyRole::Control,
        size,
        cx,
    )
}

pub fn settings_card(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.section_gap)
        .p(theme.style.space.panel_padding)
        .bg(theme.colors.surface.panel)
        .rounded(theme.style.radius.lg)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.default)
        .shadow(theme.shadow(Elevation::Panel))
}

pub fn settings_row(cx: &App) -> Div {
    let style = &cx.global::<AppTheme>().style;
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .justify_between()
        .gap(style.space.section_gap)
        .py_2p5()
        .px_3()
}

pub fn settings_field(cx: &App) -> Div {
    let style = &cx.global::<AppTheme>().style;
    v_flex().w_full().min_w_0().gap(style.space.control_gap)
}

pub fn typography<T: Styled>(element: T, role: TypographyRole, size: Size, cx: &App) -> T {
    let metrics = cx.global::<AppTheme>().style.typography(role, size);
    let family = match role {
        TypographyRole::Shortcut | TypographyRole::Metadata | TypographyRole::Code => {
            cx.theme().mono_font_family.clone()
        }
        _ => cx.theme().font_family.clone(),
    };
    element
        .font_family(family)
        .text_size(scaled(metrics.size, cx))
        .line_height(scaled(metrics.line_height, cx))
        .font_weight(metrics.weight)
}

fn scaled(length: Pixels, cx: &App) -> Pixels {
    let base_size = cx.global::<AppTheme>().style.font.size_md;
    length * (cx.theme().font_size / base_size)
}

fn field_style<T: Styled + FluentBuilder>(
    field: T,
    size: Size,
    enabled: bool,
    focused: bool,
    invalid: bool,
    cx: &App,
) -> T {
    let theme = cx.global::<AppTheme>();
    let colors = &theme.colors;
    let style = &theme.style;
    let (border_width, border_color) = if invalid {
        (style.border.width, colors.status.danger)
    } else {
        (style.border.control_width, colors.border.default)
    };
    typography(field, TypographyRole::Control, size, cx)
        .bg(colors.surface.sunken)
        .text_color(colors.text.primary)
        .rounded(control_radius(style, size))
        .border(border_width)
        .border_color(border_color)
        .when(enabled && focused, |field| {
            field.shadow(vec![focus_ring(theme, true)])
        })
        .when(!enabled, |field| field.opacity(style.disabled_opacity()))
}

fn control_radius(style: &StyleTokens, size: Size) -> Pixels {
    match size {
        Size::XSmall => style.radius.sm,
        Size::Small | Size::Medium | Size::Large | Size::Size(_) => style.radius.md,
    }
}

fn raised_surface<T: Styled>(element: T, cx: &App) -> T {
    let theme = cx.global::<AppTheme>();
    element
        .bg(theme.colors.surface.raised)
        .text_color(theme.colors.text.primary)
        .rounded(theme.style.radius.lg)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.default)
        .shadow(theme.shadow(Elevation::Popover))
}

fn focus_ring(theme: &AppTheme, inset: bool) -> BoxShadow {
    BoxShadow {
        color: theme.colors.border.focus,
        offset: point(Pixels::ZERO, Pixels::ZERO),
        blur_radius: Pixels::ZERO,
        spread_radius: theme.style.focus_ring_width(),
        inset,
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{action_button, button_state, menu_item};
    use gpui_kit::component::{h_flex, menu::PopupMenu, v_flex};
    use gpui_kit::{
        App, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, point, px,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{ThemePreference, ThemeRegistry};

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    struct Buttons(Rc<Cell<usize>>);

    impl Render for Buttons {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex().size_full().child(
                h_flex().h(px(32.)).children(
                    [
                        ("enabled", true, false),
                        ("disabled", false, false),
                        ("loading", true, true),
                    ]
                    .into_iter()
                    .map(|(label, enabled, loading)| {
                        let clicks = self.0.clone();
                        button_state(action_button(label, enabled, cx), enabled, loading, cx)
                            .label(label)
                            .w(px(100.))
                            .h(px(32.))
                            .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                    }),
                ),
            )
        }
    }

    #[gpui_kit::test]
    fn button_pointer_and_activation_follow_availability(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| Buttons(clicks.clone()));

        for (x, expected) in [(50., "PointingHand"), (150., "Arrow"), (250., "Arrow")] {
            let position = point(px(x), px(16.));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                assert_eq!(cx.debug_state()["windows"][0]["cursor_style"], expected);
            });
            window.simulate_click(position, Modifiers::default());
        }
        assert_eq!(clicks.get(), 1);
    }

    struct Menu(Entity<PopupMenu>);

    impl Render for Menu {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .cursor_default()
                .child(v_flex().w(px(200.)).child(self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn menu_row_insets_use_the_same_cursor_as_the_label(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|window, cx| {
            let clicks = clicks.clone();
            Menu(PopupMenu::build(window, cx, |menu, _, cx| {
                menu.item(menu_item("Open", true, cx).on_click(move |_, _, _| {
                    clicks.set(clicks.get() + 1);
                }))
                .item(menu_item("Unavailable", false, cx))
            }))
        });

        for (x, y, expected) in [
            (1., 14., "Arrow"),
            (5., 14., "PointingHand"),
            (100., 14., "PointingHand"),
            (195., 14., "PointingHand"),
            (100., 40., "Arrow"),
        ] {
            let position = point(px(x), px(y));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                let debug_state = cx.debug_state();
                let cursor = debug_state["windows"][0]["cursor_style"]
                    .as_str()
                    .unwrap_or("Arrow");
                assert_eq!(cursor, expected, "{x}, {y}");
            });
        }
        window.simulate_click(point(px(5.), px(14.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }
}
