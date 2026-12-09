pub mod connectors;
pub mod logs;
pub mod media_and_local_models;
pub mod models;
pub mod shell_and_general;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::IndexPath;
use gpui_kit::component::dialog::{AlertDialog, Dialog};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    alert_dialog_style, clickable, dialog_style, dialog_width, input_style, settings_card,
    settings_field, textarea_style, typography,
};

pub fn page_header(title: impl Into<SharedString>, action: Option<AnyElement>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    let title: SharedString = title.into();
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.style.space.section_gap)
        .child(
            typography(
                div(),
                TypographyRole::PageTitle,
                theme.style.default_size,
                cx,
            )
            .child(title),
        )
        .when_some(action, |header, action| {
            header.child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(action),
            )
        })
}

pub fn card_header(
    title: impl Into<SharedString>,
    description: Option<String>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let theme = cx.global::<AppTheme>();
    let title: SharedString = title.into();
    let description = description.map(SharedString::from);
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap(theme.style.space.section_gap)
        .child(
            settings_field(cx)
                .flex_1()
                .child(
                    typography(
                        div(),
                        TypographyRole::SectionTitle,
                        theme.style.default_size,
                        cx,
                    )
                    .child(title),
                )
                .when_some(description, |field, description| {
                    field.child(
                        typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(description),
                    )
                }),
        )
        .when_some(action, |header, action| {
            header.child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(action),
            )
        })
}

pub fn card_rows() -> Div {
    v_flex().w_full().min_w_0()
}

pub fn card_row(row: Div, last: bool, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    if last {
        row
    } else {
        row.border_b(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
    }
}

pub fn segmented(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    h_flex()
        .flex_wrap()
        .gap_0p5()
        .p_0p5()
        .rounded(theme.style.radius.md)
        .bg(theme.colors.state.hover)
}

pub fn field_label(label: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    let label: SharedString = label.into();
    typography(
        div(),
        TypographyRole::FieldLabel,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.secondary)
    .child(label)
}

pub fn field(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    settings_field(cx)
        .child(field_label(label, cx))
        .child(control)
}

pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let text: SharedString = text.into();
    typography(
        div(),
        TypographyRole::Caption,
        cx.global::<AppTheme>().style.default_size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.muted)
    .child(text)
}

pub fn two_column_field(
    label: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let style = cx.global::<AppTheme>().style.clone();
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(style.space.section_gap)
        .child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .pt(style.space.control_gap / 2.)
                .child(field_label(label, cx)),
        )
        .child(div().flex_1().min_w_0().child(control))
}

pub fn form_actions(cx: &App) -> Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .justify_end()
        .gap(cx.global::<AppTheme>().style.space.control_gap)
}

pub fn narrow_card(cx: &App) -> Div {
    settings_card(cx).max_w(px(520.))
}

pub fn form_card(cx: &App) -> Div {
    settings_card(cx).max_w(px(420.))
}

pub fn table_surface(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .rounded(theme.style.radius.md)
        .overflow_hidden()
}

pub fn table_head(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .bg(theme.colors.surface.raised)
        .border_b(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
}

pub fn table_head_cell(width: Option<Pixels>, flex: bool, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
        .text_color(theme.colors.text.muted)
        .when(flex, |cell| cell.flex_1().min_w_0())
        .when_some(width, |cell, width| cell.w(width).flex_shrink_0())
}

pub fn table_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> gpui_kit::Stateful<Div> {
    let theme = cx.global::<AppTheme>();
    let colors = &theme.colors;
    clickable(
        h_flex()
            .id(id)
            .w_full()
            .min_h(px(30.))
            .px_3()
            .gap_3()
            .items_center(),
        true,
    )
    .when(selected, |row| row.bg(colors.state.selected))
    .when(!selected, |row| {
        row.hover(|style| style.bg(colors.surface.canvas.blend(colors.state.hover)))
            .active(|style| style.bg(colors.surface.canvas.blend(colors.state.pressed)))
    })
}

pub fn detail_pane(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w(px(288.))
        .flex_shrink_0()
        .min_w_0()
        .gap(theme.style.space.section_gap)
        .pl_6()
        .border_l(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
}

pub fn detail_pane_stacked(cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.section_gap)
        .pt_5()
        .border_t(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
}

pub fn detail_row(label: impl Into<SharedString>, value: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    let label: SharedString = label.into();
    let value: SharedString = value.into();
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap_3()
        .child(
            typography(
                div().w(px(84.)).flex_shrink_0(),
                TypographyRole::Caption,
                theme.style.default_size,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(label),
        )
        .child(
            typography(
                div().flex_1().min_w_0(),
                TypographyRole::Caption,
                theme.style.default_size,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(value),
        )
}

pub fn input_field(
    input: &Entity<InputState>,
    enabled: bool,
    invalid: bool,
    window: &Window,
    cx: &App,
) -> Input {
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    input_style(
        Input::new(input),
        cx.global::<AppTheme>().style.default_size,
        enabled,
        focused,
        invalid,
        cx,
    )
}

pub fn textarea_field(
    input: &Entity<TextareaState>,
    enabled: bool,
    invalid: bool,
    window: &Window,
    cx: &App,
) -> Textarea {
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    textarea_style(Textarea::new(input), enabled, focused, invalid, cx)
}

pub fn styled_dialog(dialog: Dialog, preferred_width: f32, window: &Window, cx: &App) -> Dialog {
    dialog_style(dialog, dialog_width(px(preferred_width), window), cx)
}

pub fn styled_alert(
    alert: AlertDialog,
    preferred_width: f32,
    window: &Window,
    cx: &App,
) -> AlertDialog {
    alert_dialog_style(alert, dialog_width(px(preferred_width), window), cx)
}

pub fn modal_title(title: impl Into<SharedString>, cx: &App) -> AnyElement {
    let title: SharedString = title.into();
    typography(
        div(),
        TypographyRole::ModalTitle,
        cx.global::<AppTheme>().style.default_size,
        cx,
    )
    .child(title)
    .into_any_element()
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsChoice<T> {
    label: SharedString,
    value: T,
}

impl<T> SettingsChoice<T> {
    pub fn new(label: impl Into<SharedString>, value: T) -> Self {
        Self {
            label: label.into(),
            value,
        }
    }
}

impl<T: Clone + PartialEq + 'static> SelectItem for SettingsChoice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

pub fn choice_select<T: Clone + PartialEq + 'static>(
    choices: Vec<SettingsChoice<T>>,
    selected: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<SettingsChoice<T>>>> {
    let selected = selected.map(|row| IndexPath::default().row(row));
    cx.new(|cx| SelectState::new(choices, selected, window, cx))
}

pub fn is_select_confirm<T: Clone + PartialEq + 'static>(
    event: &SelectEvent<Vec<SettingsChoice<T>>>,
) -> Option<&T> {
    match event {
        SelectEvent::Confirm(Some(value)) => Some(value),
        SelectEvent::Confirm(None) => None,
    }
}
