pub mod connectors;
pub mod logs;
pub mod media_and_local_models;
pub mod models;
pub mod plugins;
pub mod shell_and_general;

use gpui_kit::base::{TestTextExt as _, h_flex, v_flex};
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::IndexPath;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use theme::{AppTheme, TypographyRole};

use crate::design::{Field, typography};

pub fn page_header(
    title: impl Into<SharedString>,
    count: Option<AnyElement>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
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
            h_flex()
                .min_w_0()
                .items_baseline()
                .gap(theme.style.space.control_gap)
                .child(
                    typography(
                        div(),
                        TypographyRole::PageTitle,
                        theme.style.default_size,
                        cx,
                    )
                    .child(title),
                )
                .children(count),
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

pub fn field(
    label: impl Into<SharedString>,
    control: impl IntoElement,
    _cx: &App,
) -> Field {
    Field::new(label).child(control)
}

pub fn caption(
    text: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::base::ObservedTextElement<Div> {
    let text: SharedString = text.into();
    typography(
        div(),
        TypographyRole::Caption,
        cx.global::<AppTheme>().style.default_size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.muted)
    .test_text(text.clone())
    .child(text)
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
