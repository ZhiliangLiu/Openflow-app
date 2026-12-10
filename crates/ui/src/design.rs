pub mod action_state;
pub mod brand;
pub mod celebration;
pub mod choice;
pub mod count_badge;
pub mod dialog;
pub mod disclosure;
pub mod drop_zone;
pub mod empty_state;
pub mod feature_row;
pub mod filter_bar;
pub mod form;
pub mod gallery;
pub mod generative_art;
pub mod hero;
pub mod hold_confirm;
pub mod icon_button;
pub mod icons;
pub mod inline_alert;
pub mod media;
pub mod menu;
pub mod overlay_panel;
pub mod page;
pub mod row;
pub mod scroll_region;
pub mod search_field;
pub mod segmented;
pub mod sidebar;
pub mod split;
pub mod stage_progress;
pub mod status;
pub mod surface;
pub mod table;
pub mod task_center;
pub(crate) mod toast;

pub use action_state::{ActionState, MultiStateButton};
pub use brand::{BrandBackdrop, CoverArt};
pub use celebration::{
    Celebration, CelebrationGate, FIRST_GENERATION, FIRST_PROJECT, celebrate_first_generation,
};
pub use choice::{ChoiceCard, ColorSwatch, ThemePreview};
pub use count_badge::CountBadge;
pub use dialog::{AppDialog, DialogActions, DialogSize, DialogVariant};
pub use disclosure::Disclosure;
pub use drop_zone::DropZone;
pub use empty_state::{EmptyState, EmptyStateVariant};
pub use feature_row::{FeatureRow, HorizontalScroller};
pub use filter_bar::{FilterBar, SelectionBar};
pub use form::{Field, FieldRow, FormActions, FormSection, SettingRow};
pub use generative_art::{ArtTone, GenerativeArt};
pub use hero::{HeroHeader, HeroHeaderVariant};
pub use hold_confirm::HoldToConfirmButton;
pub use icon_button::{IconButton, IconButtonVariant};
pub use inline_alert::InlineAlert;
pub use menu::{AppMenu, AppMenuItem};
pub use overlay_panel::OverlayPanel;
pub use page::{FloatingToolbar, PageScaffold, PageWidth, SectionHeader, ToolbarSeparator};
pub use row::Row;
pub use scroll_region::ScrollRegion;
pub use search_field::SearchField;
pub use segmented::{SegmentedControl, SegmentedItem};
pub use sidebar::{AppSidebar, NavItem, NavSection};
pub use split::{AppSplit, SplitPanel};
pub use stage_progress::StageProgress;
pub use status::{StatusBadge, StatusBadgeVariant, StatusDot, StatusTone};
pub use surface::{InteractiveSurface, Surface, SurfaceVariant};
pub use table::{ColumnAlign, ColumnWidth, SimpleTable, TableColumn, TableRow};
pub use task_center::{TaskCenterButton, TaskCenterPopover};

use gpui_kit::base::{LogicalStyledExt as _, Switch};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, Cancel, Confirm, Dialog, DialogFooter};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem};
use gpui_kit::component::tab::Tab;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, FocusableExt as _, Icon, IconName, Sizable as _, Size,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, App, BoxShadow, Div, ElementId, FocusHandle, Font, IndentAdjustment,
    InteractiveElement as _, LineFragment, ParentElement as _, Pixels, Rems, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled, Window, div, font, point, px, rems,
};
use theme::{AppTheme, Elevation, StyleTokens, TypographyRole};

const MENU_ICON_COLUMN_INSET: Rems = rems(1.5);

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
    menu_row(label.into(), enabled, false, None, None, cx)
}

pub fn danger_menu_item(label: impl Into<SharedString>, enabled: bool, cx: &App) -> PopupMenuItem {
    menu_row(label.into(), enabled, true, None, None, cx)
}

pub fn check_menu_item(
    label: impl Into<SharedString>,
    checked: bool,
    icon: Option<Icon>,
    cx: &App,
) -> PopupMenuItem {
    let leading = icon.or_else(|| checked.then(|| Icon::new(IconName::Check)));
    menu_row(label.into(), true, false, None, Some(leading), cx)
        .icon(Icon::empty())
        .checked(checked)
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
        None,
        cx,
    )
    .action(action)
}

fn menu_row(
    label: SharedString,
    enabled: bool,
    danger: bool,
    shortcut: Option<(Box<dyn Action>, Option<FocusHandle>)>,
    icon_column: Option<Option<Icon>>,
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
            .when(icon_column.is_some(), |row| row.ml(-MENU_ICON_COLUMN_INSET))
            .px_2()
            .justify_between()
            .gap(metrics.gap)
            .rounded(theme.style.radius.sm)
            .when(enabled, |row| {
                row.hover(|style| style.bg(colors.surface.raised.blend(colors.state.hover)))
                    .active(|style| style.bg(colors.surface.raised.blend(colors.state.pressed)))
            })
            .when_some(icon_column.clone().flatten(), |row, icon| {
                row.child(icon.xsmall().flex_shrink_0())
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

pub(crate) fn focusable_row(
    row: Stateful<Div>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.global::<AppTheme>();
    row.tab_index(0)
        .role(Role::Button)
        .aria_label(label)
        .focus_visible(|style| style.shadow(vec![focus_ring(theme, true)]))
}

#[expect(
    clippy::disallowed_methods,
    reason = "The shared clickable helper is the single owner of the interaction cursor, so screens never set one themselves."
)]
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
    raised_surface(dialog.width(preferred_width).close_button(false), cx)
        .p(theme.style.space.panel_padding)
}

fn dialog_close_button(cx: &App) -> Button {
    icon_button(
        "dialog-close",
        IconName::Close,
        rust_i18n::t!("shell.action.close"),
        true,
        cx,
    )
    .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx))
}

pub fn closable_dialog(dialog: Dialog) -> Dialog {
    dialog.content(|content, _, cx| {
        content
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .child(h_flex().justify_end().child(dialog_close_button(cx)))
    })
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

pub fn confirm_footer(
    cancel: impl Into<SharedString>,
    confirm: impl Into<SharedString>,
    danger: bool,
    cx: &App,
) -> DialogFooter {
    let confirm_button = action_button("dialog-confirm", true, cx).label(confirm.into());
    let confirm_button = if danger {
        confirm_button.danger()
    } else {
        confirm_button.primary()
    };
    DialogFooter::new()
        .child(
            action_button("dialog-cancel", true, cx)
                .outline()
                .label(cancel.into())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
        )
        .child(confirm_button.on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
        }))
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

pub fn wrap_text(text: &str, role: TypographyRole, size: Size, width: Pixels, cx: &App) -> String {
    let metrics = cx.global::<AppTheme>().style.typography(role, size);
    let font = Font {
        weight: metrics.weight,
        ..font(cx.theme().font_family.clone())
    };
    let mut wrapper = cx
        .text_system()
        .line_wrapper(font, scaled(metrics.size, cx));
    let fragments = [LineFragment::text(text)];
    let mut lines = Vec::new();
    let mut start = 0;
    for boundary in wrapper.wrap_line(&fragments, width, IndentAdjustment::NoIndent) {
        lines.push(text.get(start..boundary.ix).unwrap_or_default().trim());
        start = boundary.ix;
    }
    lines.push(text.get(start..).unwrap_or_default().trim());
    lines.join("\n")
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

    use super::{action_button, button_state, check_menu_item, menu_item};
    use app::test_support::TestAppHarness;
    use gpui_kit::component::{Root, WindowExt as _, h_flex, menu::PopupMenu, v_flex};
    use gpui_kit::{
        App, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
        Role, Styled as _, TestAppContext, Window, div, point, px,
    };
    use rust_i18n::t;
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{ThemePreference, ThemeRegistry};

    use crate::home::new_project::show_new_project_dialog;
    use crate::state::AppState;
    use crate::workspace::confirm_workspace_action;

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

    #[gpui_kit::test]
    fn check_menu_rows_point_across_the_check_column(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|window, cx| {
            let clicks = clicks.clone();
            Menu(PopupMenu::build(window, cx, |menu, _, cx| {
                menu.item(check_menu_item("Newest", true, None, cx)).item(
                    check_menu_item("Oldest", false, None, cx).on_click(move |_, _, _| {
                        clicks.set(clicks.get() + 1);
                    }),
                )
            }))
        });

        for (x, y, expected) in [
            (1., 14., "Arrow"),
            (5., 14., "PointingHand"),
            (14., 14., "PointingHand"),
            (14., 40., "PointingHand"),
            (100., 40., "PointingHand"),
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
        window.simulate_click(point(px(14.), px(40.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn accessible_dialogs(window: &Window) -> Vec<(Role, Option<String>)> {
        let mut dialogs: Vec<_> = gpui_kit::base::test_support::snapshots(window)
            .into_iter()
            .filter_map(|node| {
                let role = node.role()?;
                matches!(role, Role::Dialog | Role::AlertDialog)
                    .then(|| (role, node.label().map(str::to_owned)))
            })
            .collect();
        dialogs.sort_by_key(|(role, _)| format!("{role:?}"));
        dialogs
    }

    #[gpui_kit::test]
    fn styled_dialogs_are_named_by_their_localized_titles(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| DialogHost);
            Root::new(view, window, cx)
        });

        window.update(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            show_new_project_dialog(None, app_state, window, cx);
            window.open_alert_dialog(cx, |alert, window, cx| {
                confirm_workspace_action(
                    alert,
                    t!("file_tree.delete.title", name = "notes.md")
                        .into_owned()
                        .into(),
                    t!("file_tree.delete.confirm").into_owned().into(),
                    true,
                    window,
                    cx,
                )
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let alert_titles = [
            t!("file_tree.delete.title", name = "notes.md", locale = "en").into_owned(),
            t!(
                "file_tree.delete.title",
                name = "notes.md",
                locale = "zh-CN"
            )
            .into_owned(),
        ];
        let dialog_titles = [
            t!("projects.new.title", locale = "en").into_owned(),
            t!("projects.new.title", locale = "zh-CN").into_owned(),
        ];
        let dialogs = window.update(|window, _| accessible_dialogs(window));
        let alert_label = dialogs
            .iter()
            .find(|(role, _)| *role == Role::AlertDialog)
            .and_then(|(_, label)| label.clone());
        let dialog_label = dialogs
            .iter()
            .find(|(role, _)| *role == Role::Dialog)
            .and_then(|(_, label)| label.clone());
        let alert_named = alert_label
            .as_ref()
            .is_some_and(|label| alert_titles.contains(label));
        let dialog_named = dialog_label
            .as_ref()
            .is_some_and(|label| dialog_titles.contains(label));

        assert!(
            alert_named,
            "{alert_label:?} is not a localized delete confirmation title"
        );
        assert!(
            dialog_named,
            "{dialog_label:?} is not a localized new project title"
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
