use std::rc::Rc;

use gpui_kit::component::{Disableable, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};
use theme::{AppTheme, FocusRingPlacement, Interaction, StyleTheme, TypographyRole};

use crate::motion::{MotionChannel, MotionDuration, MotionEasing};

const MAX_INDENT_DEPTH: usize = 12;

type RowClick = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    leading: Option<AnyElement>,
    children: Vec<AnyElement>,
    trailing: Option<AnyElement>,
    trailing_actions: Option<AnyElement>,
    depth: usize,
    region_focused: bool,
    focus_handle: Option<FocusHandle>,
    label: Option<SharedString>,
    label_hidden: bool,
    on_click: Option<Rc<RowClick>>,
    selected: bool,
    disabled: bool,
    multiline: bool,
    instant_selection: bool,
    reserve_trailing_actions: bool,
    size: Option<Size>,
}

impl Row {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            leading: None,
            children: Vec::new(),
            trailing: None,
            trailing_actions: None,
            depth: 0,
            region_focused: false,
            focus_handle: None,
            label: None,
            label_hidden: false,
            on_click: None,
            selected: false,
            disabled: false,
            multiline: false,
            instant_selection: false,
            reserve_trailing_actions: false,
            size: None,
        }
    }

    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub fn trailing_actions(mut self, element: impl IntoElement) -> Self {
        self.trailing_actions = Some(element.into_any_element());
        self
    }

    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    pub fn instant_selection(mut self) -> Self {
        self.instant_selection = true;
        self
    }

    pub fn reserve_trailing_actions(mut self) -> Self {
        self.reserve_trailing_actions = true;
        self
    }

    pub fn region_focused(mut self, focused: bool) -> Self {
        self.region_focused = focused;
        self
    }

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub(crate) fn hide_label(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    pub(super) fn render_profile(
        self,
        profile: RowProfile,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        render_row(self, profile, window, cx)
    }
}

impl ParentElement for Row {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Sizable for Row {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Selectable for Row {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Disableable for Row {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let profile = list_profile(&theme, size);
        render_row(self, profile, window, cx)
    }
}

pub(super) struct RowProfile {
    pub(super) height: Pixels,
    padding_x: Pixels,
    gap: Pixels,
    pub(super) radius: Pixels,
    typography: TypographyRole,
    text_color: Hsla,
    selected_weight: Option<FontWeight>,
    selected_indicator: bool,
    animate_selection: bool,
    section_indicator: bool,
    role: Role,
    icon_size: Pixels,
    text_size: Size,
}

impl RowProfile {
    pub(super) fn label_inset(&self) -> Pixels {
        self.padding_x + self.icon_size + self.gap
    }
}

pub(super) fn list_profile(theme: &AppTheme, size: Size) -> RowProfile {
    let metrics = theme.style.size_metrics(size);
    RowProfile {
        height: metrics.list_row_height,
        padding_x: theme.style.space.control_padding_x,
        gap: metrics.gap,
        radius: theme.style.radius.sm,
        typography: TypographyRole::Control,
        text_color: theme.colors.text.primary,
        selected_weight: Some(FontWeight::MEDIUM),
        selected_indicator: true,
        animate_selection: true,
        section_indicator: false,
        role: Role::Button,
        icon_size: metrics.icon,
        text_size: size,
    }
}

pub(super) fn table_profile(theme: &AppTheme, size: Size) -> RowProfile {
    let metrics = theme.style.size_metrics(size);
    RowProfile {
        height: metrics.table_row_height,
        padding_x: Pixels::ZERO,
        gap: metrics.gap,
        radius: Pixels::ZERO,
        typography: TypographyRole::Body,
        text_color: theme.colors.text.primary,
        selected_weight: None,
        selected_indicator: false,
        animate_selection: false,
        section_indicator: false,
        role: Role::Row,
        icon_size: metrics.icon,
        text_size: size,
    }
}

pub(super) fn navigation_profile(
    theme: &AppTheme,
    rail: bool,
    section_indicator: bool,
) -> RowProfile {
    let metrics = theme.style.size_metrics(Size::Medium);
    let ring = theme.style.focus_ring_width();
    let height = match theme.style_theme {
        StyleTheme::Precision => metrics.button_height - ring,
        StyleTheme::Tactile => metrics.button_height + ring,
        _ => metrics.button_height,
    };
    RowProfile {
        height,
        padding_x: if rail {
            Pixels::ZERO
        } else {
            metrics.button_padding_x
        },
        gap: metrics.gap,
        radius: theme.style.radius.md,
        typography: TypographyRole::Navigation,
        text_color: theme.colors.text.secondary,
        selected_weight: Some(FontWeight::MEDIUM),
        selected_indicator: false,
        animate_selection: false,
        section_indicator,
        role: Role::Button,
        icon_size: metrics.icon,
        text_size: theme.style.default_size,
    }
}

pub(super) fn styled_text<T: Styled>(element: T, role: TypographyRole, size: Size, cx: &App) -> T {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.typography(role, size);
    element
        .font_family(theme.font_family(role))
        .text_size(super::scaled(metrics.size, cx))
        .line_height(super::scaled(metrics.line_height, cx))
        .font_weight(metrics.weight)
}

pub(super) fn selected_foreground(theme: &AppTheme, region_focused: bool) -> Hsla {
    if region_focused {
        theme.colors.accent.text
    } else {
        theme.colors.text.primary
    }
}

fn selection_factor(animate: bool, selected: bool, transitioned: impl FnOnce() -> f32) -> f32 {
    if animate {
        transitioned()
    } else if selected {
        1.
    } else {
        0.
    }
}

#[derive(Clone, Copy, Debug)]
struct RowSurfaces {
    rest: Hsla,
    selected: Hsla,
    hover: Hsla,
    pressed: Hsla,
    selected_hover: Hsla,
    selected_pressed: Hsla,
}

fn row_surfaces(theme: &AppTheme) -> RowSurfaces {
    let base = theme.transparent();
    RowSurfaces {
        rest: base,
        selected: theme.state_layer(base, Interaction::Selected),
        hover: theme.state_layer(base, Interaction::Hover),
        pressed: theme.state_layer(base, Interaction::Pressed),
        selected_hover: theme.state_layer(base, Interaction::SelectedHover),
        selected_pressed: theme.state_layer(
            theme.state_layer(base, Interaction::Selected),
            Interaction::Pressed,
        ),
    }
}

fn render_row(row: Row, profile: RowProfile, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let disabled = row.disabled;
    let selected = row.selected && !disabled;
    let has_trailing_actions = row.trailing_actions.is_some();
    let overlay_actions = has_trailing_actions && !row.reserve_trailing_actions;
    let interactive = !disabled && row.on_click.is_some();
    let handle = row.focus_handle.clone().unwrap_or_else(|| {
        let key = ElementId::Name(format!("{}-row-focus", row.id).into());
        window
            .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
    });
    let handle = if interactive {
        handle.tab_stop(true)
    } else {
        handle
    };
    let actions_handle = row.trailing_actions.as_ref().and_then(|_| {
        let key = ElementId::Name(format!("{}-actions-focus", row.id).into());
        let handle = window
            .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        (!disabled).then_some(handle)
    });
    let show_actions = selected
        || (interactive && handle.contains_focused(window, cx))
        || actions_handle
            .as_ref()
            .is_some_and(|handle| handle.contains_focused(window, cx));
    let group = SharedString::from(format!("{}-group", row.id));
    let surfaces = row_surfaces(&theme);
    let factor = selection_factor(
        profile.animate_selection && !row.instant_selection,
        selected,
        || {
            crate::motion::transition(
                (row.id.clone(), SharedString::from("row-selected")),
                if selected { 1. } else { 0. },
                MotionDuration::Normal,
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            )
        },
    );
    let background = if factor <= 0. {
        surfaces.rest
    } else {
        surfaces.selected.opacity(factor)
    };
    let hover = if selected {
        surfaces.selected_hover
    } else {
        surfaces.hover
    };
    let pressed = if selected {
        surfaces.selected_pressed
    } else {
        surfaces.pressed
    };
    let action_backdrop = if selected {
        surfaces.selected
    } else {
        surfaces.hover
    };
    let text_color = if disabled {
        theme.colors.text.muted
    } else if selected {
        selected_foreground(&theme, row.region_focused)
    } else {
        profile.text_color
    };
    let indent = (profile.icon_size + profile.gap) * row.depth.min(MAX_INDENT_DEPTH) as f32;
    let label = row.label.clone();
    let label_id = ElementId::from((row.id.clone(), "label"));
    let multiline = row.multiline;
    let row_height = profile.height;
    let radius = profile.radius;

    let mut element = div()
        .id(row.id.clone())
        .relative()
        .w_full()
        .test_support()
        .group(group.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(profile.gap)
        .pl(profile.padding_x + indent)
        .pr(profile.padding_x)
        .when(multiline, |this| {
            this.min_h(row_height).py(theme.style.space.control_gap)
        })
        .when(!multiline, |this| this.h(row_height).overflow_hidden())
        .rounded(radius)
        .when(!profile.section_indicator, |element| element.bg(background))
        .text_color(text_color)
        .aria_selected(selected)
        .role(profile.role)
        .when_some(label.clone(), |this, label| this.aria_label(label))
        .when(!disabled, |this| {
            this.hover(move |style| style.bg(hover))
                .active(move |style| style.bg(pressed))
        });

    if interactive {
        let ring = theme.focus_ring(FocusRingPlacement::Inset, background);
        element = element
            .track_focus(&handle)
            .tab_stop(true)
            .focus_visible(move |style| style.shadow(ring.clone()));
    }

    if let Some(click) = row.on_click.clone().filter(|_| !disabled) {
        let key_click = click.clone();
        let key_handle = handle.clone();
        element = element
            .on_click(move |event, window, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                (click.as_ref())(event, window, cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held
                    || !key_handle.is_focused(window)
                    || event.keystroke.modifiers.modified()
                    || !matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    return;
                }
                (key_click.as_ref())(&ClickEvent::default(), window, cx);
                cx.stop_propagation();
            });
    }

    element = element
        .when(selected && profile.selected_indicator, |this| {
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(theme.style.focus_ring_width())
                    .rounded_l(radius)
                    .bg(if row.region_focused {
                        theme.colors.accent.default
                    } else {
                        theme.colors.text.muted
                    }),
            )
        })
        .when_some(row.leading, |this, leading| {
            this.child(div().flex_shrink_0().child(leading))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(profile.gap)
                .when(!multiline, |this| this.h_full())
                .when_some(label.filter(|_| !row.label_hidden), |body, label| {
                    let text = styled_text(
                        div().id(label_id).test_support(),
                        profile.typography,
                        profile.text_size,
                        cx,
                    )
                    .when_some(
                        profile.selected_weight.filter(|_| selected),
                        |text, weight| text.font_weight(weight),
                    )
                    .child(label);
                    body.child(text)
                })
                .children(row.children),
        )
        .when_some(row.trailing, |this, trailing| {
            let group_for_trailing = group.clone();
            this.child(
                div()
                    .id(ElementId::Name(format!("{}-trailing", row.id).into()))
                    .test_support()
                    .flex_shrink_0()
                    .when(overlay_actions && show_actions, |slot| slot.opacity(0.))
                    .when(overlay_actions, |slot| {
                        slot.group_hover(group_for_trailing, |style| style.opacity(0.))
                    })
                    .child(trailing),
            )
        })
        .when_some(row.trailing_actions, |this, actions| {
            let group_for_actions = group.clone();
            this.child(
                div()
                    .id(ElementId::Name(format!("{}-actions", row.id).into()))
                    .test_support()
                    .flex_shrink_0()
                    .when(overlay_actions, |slot| {
                        slot.absolute()
                            .right(profile.padding_x)
                            .top_0()
                            .bottom_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .pl(theme.style.space.control_gap)
                            .rounded_r(radius)
                            .bg(action_backdrop)
                    })
                    .when(!show_actions, |slot| slot.invisible().opacity(0.))
                    .group_hover(group_for_actions, |style| style.visible().opacity(1.))
                    .when_some(actions_handle, |this, handle| this.track_focus(&handle))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(actions),
            )
        });

    element.into_any_element()
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::Row;
    use super::list_profile;
    use super::row_surfaces;
    use super::navigation_profile;
    use super::selected_foreground;
    use super::selection_factor;
    use super::table_profile;
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::Selectable as _;
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::Size;
    use gpui_kit::component::button::Button;
    use gpui_kit::component::input::{Input, InputState};
    use gpui_kit::component::v_flex;
    use gpui_kit::test::TestEventExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement as _,
        IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render, Styled as _, TestAppContext,
        TestSupportExt as _, Window, div, px,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{AppTheme, Interaction, StyleTheme, ThemePreference, ThemeRegistry, TypographyRole};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct RowHost {
        row_clicks: Rc<Cell<usize>>,
        action_clicks: Rc<Cell<usize>>,
        with_action: bool,
        selected: bool,
        disabled: bool,
    }

    impl Render for RowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let row_clicks = self.row_clicks.clone();
            let row = Row::new("row")
                .label("Row")
                .selected(self.selected)
                .disabled(self.disabled)
                .on_click(move |_, _, _| row_clicks.set(row_clicks.get() + 1));
            let row = if self.with_action {
                let action_clicks = self.action_clicks.clone();
                row.trailing_actions(
                    Button::new("row-action")
                        .label("Act")
                        .on_click(move |_, _, _| action_clicks.set(action_clicks.get() + 1)),
                )
            } else {
                row
            };
            v_flex().size_full().child(row)
        }
    }

    struct TrailingActionsHost {
        reserve: bool,
        selected: bool,
    }

    impl Render for TrailingActionsHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let row = Row::new("row-overlay")
                .with_size(Size::Small)
                .label("Row")
                .hide_label()
                .selected(self.selected)
                .child(
                    div()
                        .id("row-body")
                        .test_support()
                        .w_full()
                        .child("Row content"),
                )
                .trailing(div().id("row-trailing").test_support().child("Meta"))
                .trailing_actions(Button::new("row-overlay-action").label("Act"));
            let row = if self.reserve {
                row.reserve_trailing_actions()
            } else {
                row
            };
            v_flex()
                .size_full()
                .child(div().w(px(320.)).pt(px(60.)).child(row))
        }
    }

    struct RowInputHost {
        row_clicks: Rc<Cell<usize>>,
        input: Entity<InputState>,
    }

    impl Render for RowInputHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let row_clicks = self.row_clicks.clone();
            v_flex().size_full().child(
                Row::new("row")
                    .label("Row")
                    .on_click(move |_, _, _| row_clicks.set(row_clicks.get() + 1))
                    .child(Input::new(&self.input)),
            )
        }
    }

    struct NestedRowHost {
        row_clicks: Rc<Cell<usize>>,
        container_enters: Rc<Cell<usize>>,
    }

    impl Render for NestedRowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let row_clicks = self.row_clicks.clone();
            let container_enters = self.container_enters.clone();
            v_flex()
                .size_full()
                .on_key_down(move |event: &KeyDownEvent, _, _| {
                    if !event.is_held && event.keystroke.key == "enter" {
                        container_enters.set(container_enters.get() + 1);
                    }
                })
                .child(
                    Row::new("row")
                        .label("Row")
                        .on_click(move |_, _, _| row_clicks.set(row_clicks.get() + 1)),
                )
        }
    }

    fn two_line_content(line_height: Pixels) -> impl IntoElement {
        v_flex()
            .child(div().h(line_height).child("first line"))
            .child(div().h(line_height).child("second line"))
    }

    struct RowMetricsHost;

    impl Render for RowMetricsHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.global::<AppTheme>().clone();
            let size = theme.style.default_size;
            let line_height = theme
                .style
                .typography(TypographyRole::Control, size)
                .line_height;
            v_flex()
                .size_full()
                .child(Row::new("row-list-fixed").child(two_line_content(line_height)))
                .child(
                    Row::new("row-list-multiline")
                        .multiline()
                        .child(two_line_content(line_height)),
                )
                .child(
                    Row::new("row-table")
                        .child(two_line_content(line_height))
                        .render_profile(table_profile(&theme, size), window, cx),
                )
                .child(
                    Row::new("row-navigation")
                        .child(two_line_content(line_height))
                        .render_profile(navigation_profile(&theme, false, false), window, cx),
                )
        }
    }

    #[test]
    fn row_state_backgrounds_stay_translucent_over_any_parent_surface() {
        let theme = theme();
        let surfaces = row_surfaces(&theme);
        assert_eq!(surfaces.rest.a, 0.);
        assert_eq!(surfaces.rest, theme.transparent());
        for (interaction, background) in [
            ("selected", surfaces.selected),
            ("hover", surfaces.hover),
            ("pressed", surfaces.pressed),
            ("selected_hover", surfaces.selected_hover),
            ("selected_pressed", surfaces.selected_pressed),
        ] {
            assert!(background.a < 1., "{interaction} must stay translucent");
            assert_ne!(background, theme.colors.surface.panel);
        }
        assert_eq!(
            surfaces.selected,
            theme.state_layer(theme.transparent(), Interaction::Selected)
        );
        assert_eq!(
            surfaces.selected_hover,
            theme.state_layer(theme.transparent(), Interaction::SelectedHover)
        );
    }

    #[test]
    fn selection_foreground_follows_region_focus() {
        let theme = theme();
        assert_eq!(
            selected_foreground(&theme, true),
            theme.colors.accent.text,
            "focused regions paint selected rows with the accent text color"
        );
        assert_eq!(
            selected_foreground(&theme, false),
            theme.colors.text.primary,
            "unfocused regions keep the inactive selection readable"
        );
    }

    #[test]
    fn navigation_label_inset_matches_the_shared_icon_and_text_columns() {
        let theme = theme();
        let metrics = theme.style.size_metrics(Size::Medium);
        let profile = navigation_profile(&theme, false, false);
        assert_eq!(
            profile.label_inset(),
            metrics.button_padding_x + metrics.icon + metrics.gap
        );
    }

    #[test]
    fn disabled_row_drops_interaction() {
        let row = Row::new("row").disabled(true);
        assert!(row.disabled);
        assert!(row.on_click.is_none());
        assert!(row.focus_handle.is_none());
        assert_eq!(theme().style_theme, StyleTheme::Precision);
    }

    #[gpui_kit::test]
    fn row_keyboard_activation_fires_once(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: clicks.clone(),
            action_clicks: Rc::new(Cell::new(0)),
            with_action: false,
            selected: false,
            disabled: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("row").focused(), Some(true));
            window.press("enter", cx);
            window.press("space", cx);
        });
        assert_eq!(clicks.get(), 2);
    }

    #[gpui_kit::test]
    fn row_keyboard_activation_ignores_repeated_key_down(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: clicks.clone(),
            action_clicks: Rc::new(Cell::new(0)),
            with_action: false,
            selected: false,
            disabled: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("row").focused(), Some(true));
            window.key_down("enter", false, cx);
            assert_eq!(clicks.get(), 1);
            window.key_down("enter", true, cx);
            window.key_down("enter", true, cx);
            assert_eq!(clicks.get(), 1);
            window.key_up("enter", cx);
        });
        assert_eq!(clicks.get(), 1);
    }

    #[gpui_kit::test]
    fn row_keyboard_activation_does_not_reach_a_nested_container_handler(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let row_clicks = Rc::new(Cell::new(0));
        let container_enters = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| NestedRowHost {
            row_clicks: row_clicks.clone(),
            container_enters: container_enters.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("row").focused(), Some(true));
            window.press("enter", cx);
        });
        assert_eq!(row_clicks.get(), 1);
        assert_eq!(container_enters.get(), 0);
    }

    #[gpui_kit::test]
    fn row_keyboard_activation_skips_a_focused_child_input(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let (host, window) = cx.add_window_view(|window, cx| RowInputHost {
            row_clicks: clicks.clone(),
            input: cx.new(|cx| InputState::new(window, cx)),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let input = host.read(cx).input.clone();
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            window.render_frame(cx);
            assert!(handle.is_focused(window));
            window.press("enter", cx);
            window.press("space", cx);
        });
        assert_eq!(clicks.get(), 0);
    }

    #[gpui_kit::test]
    fn disabled_row_ignores_keyboard_activation(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: clicks.clone(),
            action_clicks: Rc::new(Cell::new(0)),
            with_action: false,
            selected: false,
            disabled: true,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
            window.press("space", cx);
        });
        assert_eq!(clicks.get(), 0);
    }

    #[gpui_kit::test]
    fn trailing_action_click_stays_out_of_the_row(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let row_clicks = Rc::new(Cell::new(0));
        let action_clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: row_clicks.clone(),
            action_clicks: action_clicks.clone(),
            with_action: true,
            selected: false,
            disabled: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.hover("row", cx);
            window.render_frame(cx);
            window.click("row-action", cx);
        });
        assert_eq!(action_clicks.get(), 1);
        assert_eq!(row_clicks.get(), 0);
    }

    #[gpui_kit::test]
    fn keyboard_focus_reveals_row_actions(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: Rc::new(Cell::new(0)),
            action_clicks: Rc::new(Cell::new(0)),
            with_action: true,
            selected: false,
            disabled: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("row").focused(), Some(true));
            assert!(window.find("row-actions").visible());
        });
    }

    #[gpui_kit::test]
    fn selected_row_keeps_its_trailing_action_reachable(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let row_clicks = Rc::new(Cell::new(0));
        let action_clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| RowHost {
            row_clicks: row_clicks.clone(),
            action_clicks: action_clicks.clone(),
            with_action: true,
            selected: true,
            disabled: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.find("row-actions").visible());
            window.click("row-action", cx);
        });
        assert_eq!(action_clicks.get(), 1);
        assert_eq!(row_clicks.get(), 0);
    }

    #[gpui_kit::test]
    fn trailing_actions_overlay_by_default_and_reserve_when_requested(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, overlay) = cx.add_window_view(|_, _| TrailingActionsHost {
            reserve: false,
            selected: false,
        });
        let theme = theme();
        let padding = theme.style.space.control_padding_x;
        let gap = theme.style.size_metrics(Size::Small).gap;
        let (overlay_row, overlay_body, overlay_trailing, overlay_actions) =
            overlay.update(|window, cx| {
                window.render_frame(cx);
                (
                    window.find("row-overlay").bounds(),
                    window.find("row-body").bounds(),
                    window.find("row-overlay-trailing").bounds(),
                    window.find("row-overlay-actions").bounds(),
                )
            });
        let (_, reserved) = cx.add_window_view(|_, _| TrailingActionsHost {
            reserve: true,
            selected: false,
        });
        let (reserved_body, reserved_trailing, reserved_actions) = reserved.update(|window, cx| {
            window.render_frame(cx);
            (
                window.find("row-body").bounds(),
                window.find("row-overlay-trailing").bounds(),
                window.find("row-overlay-actions").bounds(),
            )
        });
        assert!(overlay_body.size.width > reserved_body.size.width);
        assert!(overlay_trailing.origin.x > reserved_trailing.origin.x);
        assert_eq!(
            reserved_trailing.origin.x + reserved_trailing.size.width + gap,
            reserved_actions.origin.x
        );
        assert_eq!(
            overlay_actions.origin.x + overlay_actions.size.width,
            overlay_trailing.origin.x + overlay_trailing.size.width
        );
        assert_eq!(
            overlay_actions.origin.x + overlay_actions.size.width,
            overlay_row.origin.x + overlay_row.size.width - padding
        );
    }

    #[gpui_kit::test]
    fn hover_and_selection_hide_trailing_metadata_behind_the_actions(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| TrailingActionsHost {
            reserve: false,
            selected: false,
        });
        let rest_actions = window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.find("row-overlay-trailing").visible());
            assert!(!window.find("row-overlay-actions").visible());
            window.find("row-overlay-actions").bounds()
        });
        window.update(|window, cx| {
            window.hover("row-overlay", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(!window.find("row-overlay-trailing").visible());
            assert!(window.find("row-overlay-actions").visible());
            assert_eq!(window.find("row-overlay-actions").bounds(), rest_actions);
        });
        let (_, selected) = cx.add_window_view(|_, _| TrailingActionsHost {
            reserve: false,
            selected: true,
        });
        selected.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.find("row-overlay-trailing").visible());
            assert!(window.find("row-overlay-actions").visible());
        });
    }

    #[test]
    fn instant_selection_skips_the_selection_transition() {
        assert!(!Row::new("row").instant_selection);
        assert!(Row::new("row").instant_selection().instant_selection);
        let mut transition_called = false;
        assert_eq!(
            selection_factor(false, true, || {
                transition_called = true;
                0.25
            }),
            1.
        );
        assert!(!transition_called);
        assert_eq!(selection_factor(false, false, || 0.25), 0.);
        assert_eq!(selection_factor(true, true, || 0.25), 0.25);
    }

    #[test]
    fn selected_indicator_belongs_to_list_rows_only() {
        let theme = theme();
        let size = theme.style.default_size;
        let list = list_profile(&theme, size);
        assert!(list.selected_indicator);
        assert_eq!(list.selected_weight, Some(FontWeight::MEDIUM));
        let table = table_profile(&theme, size);
        assert!(!table.selected_indicator);
        assert_eq!(table.selected_weight, None);
        let navigation = navigation_profile(&theme, false, false);
        assert!(!navigation.selected_indicator);
        assert_eq!(navigation.selected_weight, Some(FontWeight::MEDIUM));
    }

    #[gpui_kit::test]
    fn multiline_list_row_grows_for_two_line_content(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| RowMetricsHost);
        window.update(|window, cx| window.render_frame(cx));
        let theme = theme();
        let size = theme.style.default_size;
        let line_height = theme
            .style
            .typography(TypographyRole::Control, size)
            .line_height;
        let padding = theme.style.space.control_gap;
        window.update(|window, _| {
            let height = window.find("row-list-multiline").bounds().size.height;
            assert_eq!(height, line_height * 2. + padding * 2.);
            assert!(height > list_profile(&theme, size).height);
        });
    }

    #[gpui_kit::test]
    fn table_and_navigation_rows_keep_their_fixed_metric_height(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| RowMetricsHost);
        window.update(|window, cx| window.render_frame(cx));
        let theme = theme();
        let size = theme.style.default_size;
        window.update(|window, _| {
            assert_eq!(
                window.find("row-table").bounds().size.height,
                table_profile(&theme, size).height
            );
            assert_eq!(
                window.find("row-navigation").bounds().size.height,
                navigation_profile(&theme, false, false).height
            );
        });
    }
}
