use std::f32::consts::PI;
use std::rc::Rc;

use gpui_kit::base::{
    Button, Checkbox, CheckboxIndicator, CheckboxState, NumberInput as BaseNumberInput,
    StyledExt as _, Switch, SwitchThumb, SwitchTrack, TestSupportExt as _, Toggle, h_flex,
};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, ClickEvent, Div, ElementId, Entity, FocusHandle, Focusable as _,
    Hsla, InteractiveElement, Interactivity, IntoElement, ParentElement, Pixels, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Toggled, Window, div, px,
    radians,
};
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, Interaction, StyleTokens, TypographyRole};

use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing, MotionSpring};

use super::icons::{Concept, concept};
use super::surface::layout_style;
use super::{projected_kit_size, scaled, typography};

pub fn shortcut_keycap(shortcut: Kbd, cx: &App) -> Kbd {
    let theme = cx.global::<AppTheme>();
    typography(
        shortcut,
        TypographyRole::Shortcut,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.primary)
    .flex_shrink_0()
    .px(theme.style.space.control_padding_x)
    .py(theme.style.border.width)
    .rounded(theme.style.radius.xs)
    .border(theme.style.border.width)
    .border_color(theme.colors.border.default)
    .bg(theme.colors.surface.raised)
}

type BoolChangeHandler = dyn Fn(&bool, &mut Window, &mut App);
type BoolCallback = dyn Fn(bool, &mut Window, &mut App);
type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldFrameState {
    pub(crate) focused: bool,
    pub(crate) invalid: bool,
    pub(crate) disabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct FieldFrameStyle {
    background: Hsla,
    border_width: Pixels,
    border_color: Hsla,
    focus_ring: Vec<BoxShadow>,
}

fn field_frame_style(theme: &AppTheme, state: FieldFrameState) -> FieldFrameStyle {
    if state.disabled {
        return FieldFrameStyle {
            background: theme.state_layer(theme.colors.surface.sunken, Interaction::Hover),
            border_width: Pixels::ZERO,
            border_color: theme.transparent(),
            focus_ring: Vec::new(),
        };
    }
    FieldFrameStyle {
        background: theme.colors.surface.sunken,
        border_width: theme.style.border.width,
        border_color: if state.invalid {
            theme.colors.status.danger
        } else if state.focused {
            theme.transparent()
        } else {
            theme.border_control()
        },
        focus_ring: if state.focused {
            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken)
        } else {
            Vec::new()
        },
    }
}

fn field_frame_with_style(theme: &AppTheme, state: FieldFrameState, tokens: FieldFrameStyle) -> Div {
    let hover_border = theme.border_strong();
    let has_focus_ring = !tokens.focus_ring.is_empty();
    let focus_ring = tokens.focus_ring;
    let text_color = if state.disabled {
        theme.colors.text.muted
    } else {
        theme.colors.text.primary
    };
    div()
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .text_color(text_color)
        .rounded(theme.style.radius.md)
        .border(tokens.border_width)
        .border_color(tokens.border_color)
        .bg(tokens.background)
        .when(has_focus_ring, move |frame| frame.shadow(focus_ring))
        .when(!state.disabled && !state.invalid && !state.focused, move |frame| {
            frame.hover(move |style| style.border_color(hover_border))
        })
        .when(state.disabled, |frame| {
            frame.capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
        })
}

pub(crate) fn field_frame(theme: &AppTheme, state: FieldFrameState) -> Div {
    field_frame_with_style(theme, state, field_frame_style(theme, state))
}

pub(crate) fn search_field_frame(theme: &AppTheme, state: FieldFrameState) -> Div {
    let mut tokens = field_frame_style(theme, state);
    if !state.disabled && !state.invalid && !state.focused {
        tokens.border_color = theme.colors.border.default;
    }
    field_frame_with_style(theme, state, tokens)
}

pub(crate) fn trailing_field_padding(padding_x: Pixels, has_trailing: bool) -> Pixels {
    if has_trailing {
        (padding_x - Size::Medium.input_px()).max(Pixels::ZERO)
    } else {
        padding_x
    }
}

pub(crate) fn inner_height(theme: &AppTheme, height: Pixels) -> Pixels {
    (height - theme.style.border.width * 2.).max(Pixels::ZERO)
}

pub(crate) fn field_control<T: Styled>(
    control: T,
    role: TypographyRole,
    size: Size,
    height: Option<Pixels>,
    color: Hsla,
    cx: &App,
) -> T {
    let control = typography(control, role, size, cx)
        .w_full()
        .min_w_0()
        .px(Pixels::ZERO)
        .py(Pixels::ZERO)
        .text_color(color);
    match height {
        Some(height) => control.h(height).flex_1(),
        None => control.flex_1(),
    }
}

fn read_only_input_field(
    id: ElementId,
    value: Option<SharedString>,
    aria_label: Option<SharedString>,
    end_aligned: bool,
    size: Size,
    style: StyleRefinement,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.size_metrics(size);
    let (text, color) = match value {
        Some(text) if !text.is_empty() => (text, theme.colors.text.primary),
        _ => (SharedString::from("—"), theme.colors.text.muted),
    };
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .when_some(aria_label, |element, label| element.aria_label(label))
        .h(scaled(metrics.input_height, cx))
        .px(scaled(metrics.input_padding_x, cx))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .when(end_aligned, |element| element.justify_end())
        .child(
            typography(div().min_w_0(), TypographyRole::Control, size, cx)
                .text_color(color)
                .child(text),
        )
        .refine_style(&layout_style(style))
}

#[derive(IntoElement)]
pub struct InputField {
    state: Option<Entity<InputState>>,
    read_only_value: Option<SharedString>,
    invalid: bool,
    read_only: bool,
    aria_label: Option<SharedString>,
    cleanable: bool,
    mask_toggle: bool,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    end_aligned: bool,
    size: Option<Size>,
    disabled: bool,
    font_family_role: Option<TypographyRole>,
    field_id: Option<ElementId>,
    style: StyleRefinement,
}

impl InputField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: Some(state.clone()),
            read_only_value: None,
            invalid: false,
            read_only: false,
            aria_label: None,
            cleanable: false,
            mask_toggle: false,
            prefix: None,
            suffix: None,
            end_aligned: false,
            size: None,
            disabled: false,
            font_family_role: None,
            field_id: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn read_only_value(text: impl Into<SharedString>) -> Self {
        Self {
            state: None,
            read_only_value: Some(text.into()),
            invalid: false,
            read_only: false,
            aria_label: None,
            cleanable: false,
            mask_toggle: false,
            prefix: None,
            suffix: None,
            end_aligned: false,
            size: None,
            disabled: false,
            font_family_role: None,
            field_id: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub(crate) fn mask_toggle(mut self) -> Self {
        self.mask_toggle = true;
        self
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    pub fn end_aligned(mut self, end: bool) -> Self {
        self.end_aligned = end;
        self
    }

    pub(crate) fn font_family_role(mut self, role: TypographyRole) -> Self {
        self.font_family_role = Some(role);
        self
    }

    pub(crate) fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.field_id = Some(id.into());
        self
    }
}

impl Sizable for InputField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for InputField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for InputField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for InputField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let InputField {
            state,
            read_only_value,
            invalid,
            read_only,
            aria_label,
            cleanable,
            mask_toggle,
            prefix,
            suffix,
            end_aligned,
            size,
            disabled,
            font_family_role,
            field_id,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let static_value =
            read_only_value.or_else(|| state.as_ref().map(|state| state.read(cx).value()));
        let static_id = match (field_id.clone(), state.as_ref()) {
            (Some(id), _) => id,
            (None, Some(state)) => ElementId::from(("input-field-readonly", state.entity_id())),
            (None, None) => ElementId::Name(
                format!(
                    "input-field-readonly-value-{}",
                    static_value
                        .as_ref()
                        .map(|text| text.to_string())
                        .unwrap_or_default()
                )
                .into(),
            ),
        };
        let state = match state {
            Some(state) if !read_only => state,
            _ => {
                return read_only_input_field(
                    static_id,
                    static_value,
                    aria_label,
                    end_aligned,
                    size,
                    style,
                    cx,
                )
                .into_any_element();
            }
        };
        let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
        let has_suffix = suffix.is_some()
            || mask_toggle
            || (cleanable && !disabled && !state.read(cx).value().is_empty());
        let padding_x = scaled(metrics.input_padding_x, cx);
        let trailing_padding = trailing_field_padding(padding_x, has_suffix);
        let color = if disabled {
            theme.colors.text.muted
        } else {
            theme.colors.text.primary
        };
        let mut input = Input::new(&state);
        if let Some(field_id) = field_id {
            input = input.id(field_id);
        }
        let mut input = input
            .appearance(false)
            .bordered(false)
            .focus_ring(false)
            .disabled(disabled)
            .cleanable(cleanable)
            .gap(scaled(metrics.gap, cx));
        if mask_toggle {
            input = input.mask_toggle();
        }
        if let Some(label) = aria_label {
            input = input.aria_label(label);
        }
        if let Some(prefix) = prefix {
            input = input.prefix(prefix);
        }
        if let Some(suffix) = suffix {
            input = input.suffix(suffix);
        }
        let input = field_control(
            input,
            TypographyRole::Control,
            size,
            Some(scaled(inner_height(theme, metrics.input_height), cx)),
            color,
            cx,
        );
        let input = match font_family_role {
            Some(role) => input.font_family(theme.style.typography(role, size).family),
            None => input,
        };
        field_frame(
            theme,
            FieldFrameState {
                focused,
                invalid,
                disabled,
            },
        )
        .h(scaled(metrics.input_height, cx))
        .pl(padding_x)
        .pr(trailing_padding)
        .child(input)
        .refine_style(&layout_style(style))
        .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct TextareaField {
    state: Entity<TextareaState>,
    invalid: bool,
    frameless: bool,
    aria_label: Option<SharedString>,
    size: Option<Size>,
    disabled: bool,
    font_family_role: Option<TypographyRole>,
    style: StyleRefinement,
}

impl TextareaField {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self {
            state: state.clone(),
            invalid: false,
            frameless: false,
            aria_label: None,
            size: None,
            disabled: false,
            font_family_role: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn frameless(mut self, frameless: bool) -> Self {
        self.frameless = frameless;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub(crate) fn font_family_role(mut self, role: TypographyRole) -> Self {
        self.font_family_role = Some(role);
        self
    }
}

impl Sizable for TextareaField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for TextareaField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for TextareaField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for TextareaField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let TextareaField {
            state,
            invalid,
            frameless,
            aria_label,
            size,
            disabled,
            font_family_role,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
        let color = if disabled {
            theme.colors.text.muted
        } else {
            theme.colors.text.primary
        };
        let mut textarea = Textarea::new(&state)
            .appearance(false)
            .bordered(false)
            .disabled(disabled);
        if let Some(label) = aria_label {
            textarea = textarea.aria_label(label);
        }
        let textarea = field_control(textarea, TypographyRole::Multiline, size, None, color, cx);
        let textarea = match font_family_role {
            Some(role) => textarea.font_family(theme.style.typography(role, size).family),
            None => textarea,
        };
        if frameless {
            return div()
                .w_full()
                .min_w_0()
                .refine_style(&layout_style(style))
                .child(textarea)
                .into_any_element();
        }
        let textarea = textarea.h_full();
        field_frame(
            theme,
            FieldFrameState {
                focused,
                invalid,
                disabled,
            },
        )
        .px(scaled(metrics.input_padding_x, cx))
        .py(scaled(theme.style.space.control_gap, cx))
        .child(textarea)
        .refine_style(&layout_style(style))
        .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    state: Entity<SelectState<D>>,
    invalid: bool,
    placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    cleanable: bool,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl<D> SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    pub fn new(state: &Entity<SelectState<D>>) -> Self {
        Self {
            state: state.clone(),
            invalid: false,
            placeholder: None,
            accessibility_label: None,
            cleanable: false,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }
}

impl<D> Sizable for SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl<D> Disableable for SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<D> Styled for SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<D> RenderOnce for SelectField<D>
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let SelectField {
            state,
            invalid,
            placeholder,
            accessibility_label,
            cleanable,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
        let color = if disabled {
            theme.colors.text.muted
        } else {
            theme.colors.text.primary
        };
        let select = Select::new(&state)
            .appearance(false)
            .focus_ring(false)
            .border(Pixels::ZERO)
            .with_size(projected_kit_size(metrics))
            .disabled(disabled)
            .cleanable(cleanable)
            .when_some(placeholder, |select, placeholder| {
                select.placeholder(placeholder)
            })
            .when_some(accessibility_label, |select, label| {
                select.accessibility_label(label)
            });
        let select = field_control(
            select,
            TypographyRole::Control,
            size,
            Some(scaled(inner_height(theme, metrics.input_height), cx)),
            color,
            cx,
        );
        field_frame(
            theme,
            FieldFrameState {
                focused,
                invalid,
                disabled,
            },
        )
        .h(scaled(metrics.input_height, cx))
        .px(scaled(metrics.input_padding_x, cx))
        .child(div().flex_1().min_w_0().h_full().child(select))
        .refine_style(&layout_style(style))
        .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct NumberField {
    state: Entity<InputState>,
    suffix: Option<SharedString>,
    invalid: bool,
    aria_label: Option<SharedString>,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl NumberField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            suffix: None,
            invalid: false,
            aria_label: None,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = Some(suffix.into());
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }
}

impl Sizable for NumberField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for NumberField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for NumberField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn step_button(
    button: Button,
    label: SharedString,
    icon: Icon,
    side: Pixels,
    foreground: Hsla,
    muted: Hsla,
    hover: Hsla,
    pressed: Hsla,
) -> Button {
    button
        .accessibility_label(label)
        .w(side)
        .h(side)
        .flex_shrink_0()
        .text_color(foreground)
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .styles(move |styles| styles.disabled(move |style| style.text_color(muted)))
        .child(icon)
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let NumberField {
            state,
            suffix,
            invalid,
            aria_label,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
        let color = if disabled {
            theme.colors.text.muted
        } else {
            theme.colors.text.primary
        };
        let inner = scaled(inner_height(theme, metrics.input_height), cx);
        let icon_size = scaled(metrics.icon, cx);
        let suffix = suffix.map(|suffix| {
            typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(suffix)
                .debug_selector(|| "number-field-suffix".into())
                .into_any_element()
        });
        let mut input = Input::new(&state)
            .appearance(false)
            .bordered(false)
            .focus_ring(false)
            .disabled(disabled)
            .gap(scaled(metrics.gap, cx));
        if let Some(label) = aria_label.clone() {
            input = input.aria_label(label);
        }
        if let Some(suffix) = suffix {
            input = input.suffix(suffix);
        }
        let input = field_control(input, TypographyRole::Control, size, Some(inner), color, cx);
        let button_text = if disabled {
            theme.colors.text.muted
        } else {
            theme.colors.text.secondary
        };
        let button_muted = theme.colors.text.muted;
        let hover = theme.colors.state.hover;
        let pressed = theme.colors.state.pressed;
        let minus_icon = Icon::new(concept(Concept::Minus)).with_size(Size::Size(icon_size));
        let plus_icon = Icon::new(concept(Concept::Add)).with_size(Size::Size(icon_size));
        let mut number = BaseNumberInput::new(&state)
            .stepper(true)
            .disabled(disabled)
            .input(input)
            .decrement_button({
                let label = SharedString::from(t!("design.number.decrease").into_owned());
                move |button| {
                    step_button(
                        button,
                        label,
                        minus_icon,
                        inner,
                        button_text,
                        button_muted,
                        hover,
                        pressed,
                    )
                }
            })
            .increment_button({
                let label = SharedString::from(t!("design.number.increase").into_owned());
                move |button| {
                    step_button(
                        button,
                        label,
                        plus_icon,
                        inner,
                        button_text,
                        button_muted,
                        hover,
                        pressed,
                    )
                }
            });
        if let Some(label) = aria_label {
            number = number.accessibility_label(label);
        }
        let number = field_control(
            number,
            TypographyRole::Control,
            size,
            Some(inner),
            color,
            cx,
        );
        field_frame(
            theme,
            FieldFrameState {
                focused,
                invalid,
                disabled,
            },
        )
        .h(scaled(metrics.input_height, cx))
        .px(scaled(metrics.input_padding_x, cx))
        .child(number)
        .refine_style(&layout_style(style))
        .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CheckboxFieldMetrics {
    indicator: Pixels,
    icon: Pixels,
    gap: Pixels,
    hit: Pixels,
}

fn checkbox_field_metrics(style: &StyleTokens, size: Size) -> CheckboxFieldMetrics {
    let metrics = style.size_metrics(size);
    CheckboxFieldMetrics {
        indicator: metrics.checkbox,
        icon: metrics.checkbox - style.border.width * 4.,
        gap: metrics.gap,
        hit: metrics.button_height,
    }
}

#[derive(IntoElement)]
pub struct CheckboxField {
    id: ElementId,
    checked: bool,
    indeterminate: bool,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    tooltip: Option<SharedString>,
    on_change: Option<Rc<BoolChangeHandler>>,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl CheckboxField {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            indeterminate: false,
            label: None,
            accessibility_label: None,
            tooltip: None,
            on_change: None,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for CheckboxField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for CheckboxField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for CheckboxField {
    fn selected(mut self, selected: bool) -> Self {
        self.checked = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.checked
    }
}

impl Styled for CheckboxField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for CheckboxField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let CheckboxField {
            id,
            checked,
            indeterminate,
            label,
            accessibility_label,
            tooltip,
            on_change,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = checkbox_field_metrics(&theme.style, size);
        let state = if indeterminate {
            CheckboxState::Indeterminate
        } else if checked {
            CheckboxState::Checked
        } else {
            CheckboxState::Unchecked
        };
        let active = state != CheckboxState::Unchecked;
        let indicator_size = scaled(metrics.indicator, cx);
        let icon_size = scaled(metrics.icon, cx);
        let gap = scaled(metrics.gap, cx);
        let hit = scaled(metrics.hit, cx);
        let has_label = label.is_some();
        let group = SharedString::from(format!("checkbox-field-{id}"));
        let hover_border = theme.border_strong();
        let ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let indicator = div()
            .id((id.clone(), "indicator"))
            .size(indicator_size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.style.radius.xs)
            .border(theme.style.border.width)
            .border_color(if active {
                theme.colors.accent.default
            } else {
                theme.colors.border.default
            })
            .bg(if active {
                theme.colors.accent.default
            } else {
                theme.colors.surface.sunken
            })
            .when(!disabled && !active, {
                let group = group.clone();
                move |indicator| {
                    indicator.group_hover(group, move |style| style.border_color(hover_border))
                }
            })
            .child(
                CheckboxIndicator::new()
                    .state(state)
                    .disabled(disabled)
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked && !indeterminate, |indicator| {
                        indicator.child(
                            Icon::new(concept(Concept::Copied))
                                .with_size(Size::Size(icon_size))
                                .text_color(theme.colors.text.on_accent),
                        )
                    })
                    .when(indeterminate, |indicator| {
                        indicator.child(
                            Icon::new(concept(Concept::Minus))
                                .with_size(Size::Size(icon_size))
                                .text_color(theme.colors.text.on_accent),
                        )
                    }),
            );
        let checkbox = Checkbox::new(id.clone())
            .state(state)
            .disabled(disabled)
            .when_some(
                accessibility_label.or_else(|| label.clone()),
                |checkbox, label| checkbox.accessibility_label(label),
            )
            .on_change(move |next, _, window, cx| {
                if let Some(handler) = on_change.as_ref() {
                    handler(&(next == CheckboxState::Checked), window, cx);
                }
            })
            .group(group)
            .flex()
            .items_center()
            .gap(gap)
            .min_h(hit)
            .cursor_default()
            .when(!has_label, |checkbox| checkbox.min_w(hit).justify_center())
            .focus_visible(move |style| style.shadow(ring))
            .when(disabled, |checkbox| {
                checkbox.opacity(theme.style.disabled_opacity())
            })
            .child(indicator)
            .when_some(label, |checkbox, label| {
                checkbox.child(
                    typography(div().min_w_0(), TypographyRole::Control, size, cx)
                        .text_color(theme.colors.text.primary)
                        .child(label),
                )
            });
        checkbox
            .when_some(tooltip, |checkbox, tooltip| {
                checkbox.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .refine_style(&layout_style(style))
            .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SwitchFieldMetrics {
    width: Pixels,
    height: Pixels,
    thumb: Pixels,
    hit: Pixels,
}

fn switch_field_metrics(style: &StyleTokens, size: Size) -> SwitchFieldMetrics {
    let metrics = style.size_metrics(size);
    SwitchFieldMetrics {
        width: metrics.switch_width,
        height: metrics.switch_height,
        thumb: metrics.switch_height - style.border.width * 4.,
        hit: metrics.button_height,
    }
}

#[derive(IntoElement)]
pub struct SwitchField {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    description: Option<SharedString>,
    divider: bool,
    accessibility_label: Option<SharedString>,
    on_change: Option<Rc<BoolChangeHandler>>,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl SwitchField {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            label: None,
            description: None,
            divider: true,
            accessibility_label: None,
            on_change: None,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for SwitchField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for SwitchField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for SwitchField {
    fn selected(mut self, selected: bool) -> Self {
        self.checked = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.checked
    }
}

impl Styled for SwitchField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SwitchField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let SwitchField {
            id,
            checked,
            label,
            description,
            divider,
            accessibility_label,
            on_change,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>().clone();
        let theme = &theme;
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = switch_field_metrics(&theme.style, size);
        let has_text = label.is_some() || description.is_some();
        let has_description = description.is_some();
        let focus = window
            .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focus_visible = focus.is_focused(window) && window.last_input_was_keyboard();
        let focus_ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let track_width = scaled(metrics.width, cx);
        let track_height = scaled(metrics.height, cx);
        let thumb_side = scaled(metrics.thumb, cx);
        let border = theme.style.border.width;
        let inset = border * 2.;
        let travel = (track_width - thumb_side - inset * 2.)
            .max(Pixels::ZERO)
            .as_f32();
        let thumb_target = if checked { travel } else { 0. };
        let thumb_offset = px(motion::spring(
            (id.clone(), "thumb"),
            thumb_target,
            MotionSpring::Control,
            window,
            cx,
        ));
        let track_ring = focus_ring.clone();
        let track = SwitchTrack::new((id.clone(), "track"))
            .checked(checked)
            .disabled(disabled)
            .w(track_width)
            .h(track_height)
            .flex_shrink_0()
            .rounded(theme.style.radius.full)
            .border(border)
            .border_color(if checked {
                theme.colors.accent.default
            } else {
                theme.colors.border.default
            })
            .bg(if checked {
                theme.colors.accent.default
            } else {
                theme.colors.state.pressed
            })
            .p(inset - border)
            .flex()
            .items_center()
            .when(focus_visible && has_text, move |track| {
                track.shadow(track_ring)
            })
            .child(
                SwitchThumb::new(checked)
                    .disabled(disabled)
                    .size(thumb_side)
                    .rounded(theme.style.radius.full)
                    .bg(if checked {
                        theme.colors.text.on_accent
                    } else {
                        theme.colors.surface.raised
                    })
                    .ml(thumb_offset),
            );
        let mut switch = Switch::new(id)
            .checked(checked)
            .disabled(disabled)
            .track_focus(&focus)
            .when_some(
                accessibility_label.or_else(|| label.clone()),
                |switch, label| switch.accessibility_label(label),
            )
            .flex()
            .flex_row()
            .items_center()
            .when(has_text, |switch| switch.w_full().justify_between())
            .min_h(scaled(metrics.hit, cx))
            .gap(scaled(theme.style.space.control_gap, cx))
            .cursor_default()
            .when(divider, |switch| {
                switch
                    .py(scaled(theme.style.space.row_padding_y, cx))
                    .border_b(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
            })
            .when(!divider && has_description, |switch| {
                switch.pt(scaled(theme.style.space.row_padding_y, cx))
            })
            .when(!has_text, |switch| {
                switch
                    .min_w(scaled(metrics.hit, cx))
                    .justify_center()
                    .flex_shrink_0()
            })
            .when(disabled, |switch| {
                switch.opacity(theme.style.disabled_opacity())
            })
            .when(!has_text && focus_visible, move |switch| {
                switch.shadow(focus_ring)
            })
            .when_some(on_change, |switch, handler| {
                switch.on_change(move |next, _, window, cx| handler(&next, window, cx))
            });
        if let Some(label) = label {
            let mut column = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(scaled(theme.style.space.field_detail_gap / 2., cx))
                .child(
                    typography(div().min_w_0(), TypographyRole::Control, size, cx)
                        .text_color(theme.colors.text.primary)
                        .child(label),
                );
            if let Some(description) = description {
                column = column.child(
                    typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(description),
                );
            }
            switch = switch.child(column);
        } else if let Some(description) = description {
            switch = switch.child(
                typography(div().flex_1().min_w_0(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(description),
            );
        }
        switch = switch.child(track);
        switch.refine_style(&layout_style(style)).into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ChipColors {
    background: Hsla,
    border: Hsla,
    text: Hsla,
}

fn filter_chip_colors(theme: &AppTheme, selected: bool) -> ChipColors {
    if selected {
        ChipColors {
            background: theme.colors.accent.subtle,
            border: theme.colors.accent.default,
            text: theme.colors.text.primary,
        }
    } else {
        ChipColors {
            background: theme.colors.surface.raised,
            border: theme.colors.border.subtle,
            text: theme.colors.text.secondary,
        }
    }
}

fn toggle_chip_colors(theme: &AppTheme, selected: bool) -> ChipColors {
    if selected {
        ChipColors {
            background: theme.colors.state.selected,
            border: theme.colors.accent.default,
            text: theme.colors.text.primary,
        }
    } else {
        ChipColors {
            background: theme.colors.surface.raised,
            border: theme.colors.border.subtle,
            text: theme.colors.text.secondary,
        }
    }
}

fn chip_opacity(theme: &AppTheme, disabled: bool) -> f32 {
    if disabled {
        theme.style.disabled_opacity()
    } else {
        1.
    }
}

#[derive(IntoElement)]
pub struct FilterChip {
    id: ElementId,
    label: SharedString,
    selected: bool,
    leading: Option<AnyElement>,
    icon: Option<Icon>,
    tooltip: Option<SharedString>,
    on_click: Option<Rc<ClickHandler>>,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl FilterChip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            leading: None,
            icon: None,
            tooltip: None,
            on_click: None,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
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

impl Sizable for FilterChip {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for FilterChip {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for FilterChip {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Styled for FilterChip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for FilterChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let FilterChip {
            id,
            label,
            selected,
            leading,
            icon,
            tooltip,
            on_click,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let colors = filter_chip_colors(theme, selected);
        let hover = theme.state_layer(colors.background, Interaction::Hover);
        let pressed = theme.state_layer(colors.background, Interaction::Pressed);
        let ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let disabled_opacity = chip_opacity(theme, disabled);
        let button = Button::new(id)
            .selected(selected)
            .disabled(disabled)
            .accessibility_label(label.clone())
            .aria_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .cursor_default()
            .h(scaled(metrics.button_height, cx))
            .px(scaled(metrics.button_padding_x, cx))
            .gap(scaled(metrics.gap, cx))
            .rounded(theme.style.radius.full)
            .border(theme.style.border.width)
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.text)
            .when(!disabled, move |button| {
                button
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .focus_visible(move |style| style.shadow(ring))
            })
            .when(disabled, move |button| button.opacity(disabled_opacity));
        let mut button = typography(button, TypographyRole::Control, size, cx);
        if let Some(leading) = leading {
            button = button.child(leading);
        }
        if let Some(icon) = icon {
            button = button.child(
                icon.with_size(Size::Size(scaled(metrics.icon, cx)))
                    .text_color(colors.text),
            );
        }
        button
            .child(label)
            .when_some(on_click, |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(tooltip, |button, tooltip| {
                button.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .refine_style(&layout_style(style))
    }
}

#[derive(IntoElement)]
pub struct ToggleChip {
    id: ElementId,
    label: SharedString,
    selected: bool,
    icon: Option<Icon>,
    accessibility_label: Option<SharedString>,
    tooltip: Option<SharedString>,
    on_change: Option<Rc<BoolCallback>>,
    size: Option<Size>,
    disabled: bool,
    style: StyleRefinement,
}

impl ToggleChip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            icon: None,
            accessibility_label: None,
            tooltip: None,
            on_change: None,
            size: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for ToggleChip {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for ToggleChip {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for ToggleChip {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Styled for ToggleChip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ToggleChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ToggleChip {
            id,
            label,
            selected,
            icon,
            accessibility_label,
            tooltip,
            on_change,
            size,
            disabled,
            style,
        } = self;
        let theme = cx.global::<AppTheme>();
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let colors = toggle_chip_colors(theme, selected);
        let hover = theme.state_layer(colors.background, Interaction::Hover);
        let pressed = theme.state_layer(colors.background, Interaction::Pressed);
        let ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let disabled_opacity = chip_opacity(theme, disabled);
        let accessible_label = accessibility_label.unwrap_or_else(|| label.clone());
        let chip = Toggle::new(id)
            .pressed(selected)
            .disabled(disabled)
            .accessibility_label(accessible_label)
            .cursor_default()
            .h(scaled(metrics.button_height, cx))
            .px(scaled(metrics.button_padding_x, cx))
            .gap(scaled(metrics.gap, cx))
            .rounded(theme.style.radius.md)
            .border(theme.style.border.width)
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.text)
            .when(!disabled, move |chip| {
                chip.hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .focus_visible(move |style| style.shadow(ring))
            })
            .when(disabled, move |chip| chip.opacity(disabled_opacity))
            .when_some(on_change, |chip, handler| {
                chip.on_change(move |next, _, window, cx| handler(next, window, cx))
            });
        let mut chip = typography(chip, TypographyRole::Control, size, cx);
        if let Some(icon) = icon {
            chip = chip.child(
                icon.with_size(Size::Size(scaled(metrics.icon, cx)))
                    .text_color(colors.text),
            );
        }
        chip.child(label)
            .when_some(tooltip, |chip, tooltip| {
                chip.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .refine_style(&layout_style(style))
    }
}

#[derive(Default, IntoElement)]
pub struct ToggleGroup {
    children: Vec<AnyElement>,
}

impl ToggleGroup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl ParentElement for ToggleGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ToggleGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .children(self.children)
    }
}

fn select_trigger_chevron_rotation(open: bool) -> f32 {
    if open { PI } else { 0. }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectTriggerVariant {
    #[default]
    Field,
    Ghost,
}

#[derive(IntoElement)]
pub struct SelectTrigger {
    id: ElementId,
    base: Button,
    variant: SelectTriggerVariant,
    label: Option<SharedString>,
    placeholder: Option<SharedString>,
    icon: Option<Icon>,
    invalid: bool,
    accessibility_label: Option<SharedString>,
    tooltip: Option<SharedString>,
    size: Option<Size>,
    disabled: bool,
    selected: bool,
    open: bool,
    focus: Option<FocusHandle>,
}

impl SelectTrigger {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            id: id.clone(),
            base: Button::new(id),
            variant: SelectTriggerVariant::default(),
            label: None,
            placeholder: None,
            icon: None,
            invalid: false,
            accessibility_label: None,
            tooltip: None,
            size: None,
            disabled: false,
            selected: false,
            open: false,
            focus: None,
        }
    }

    pub fn variant(mut self, variant: SelectTriggerVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }
}

impl Sizable for SelectTrigger {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for SelectTrigger {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for SelectTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl Styled for SelectTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SelectTrigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for SelectTrigger {}

impl DropdownMenu for SelectTrigger {}

impl RenderOnce for SelectTrigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let SelectTrigger {
            id,
            mut base,
            variant,
            label,
            placeholder,
            icon,
            invalid,
            accessibility_label,
            tooltip,
            size,
            disabled,
            selected,
            open,
            focus,
        } = self;
        let focus_handle = focus.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let keyboard_focused =
            !disabled && focus_handle.is_focused(window) && window.last_input_was_keyboard();
        let ghost = variant == SelectTriggerVariant::Ghost;
        let theme = cx.global::<AppTheme>().clone();
        let theme = &theme;
        let size = size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let rest_field = field_frame_style(
            theme,
            FieldFrameState {
                focused: false,
                invalid,
                disabled,
            },
        );
        let focus_field = field_frame_style(
            theme,
            FieldFrameState {
                focused: true,
                invalid,
                disabled,
            },
        );
        let active = !disabled && (selected || open);
        let selected_background = theme.colors.state.selected;
        let hover_overlay = theme.state_layer(theme.transparent(), Interaction::Hover);
        let pressed_overlay = theme.state_layer(theme.transparent(), Interaction::Pressed);
        let selected_hover = theme.state_layer(selected_background, Interaction::Hover);
        let selected_pressed = theme.state_layer(selected_background, Interaction::Pressed);
        let background = if ghost {
            if active {
                selected_background
            } else {
                theme.transparent()
            }
        } else if disabled {
            rest_field.background
        } else if active {
            selected_background
        } else {
            rest_field.background
        };
        let field_focus_clear = !ghost && keyboard_focused && !invalid;
        let border_width = if ghost {
            Pixels::ZERO
        } else {
            theme.style.border.width
        };
        let border_color = if ghost {
            theme.transparent()
        } else if disabled {
            rest_field.border_color
        } else if invalid {
            theme.colors.status.danger
        } else if field_focus_clear {
            theme.transparent()
        } else if active {
            theme.colors.accent.default
        } else {
            rest_field.border_color
        };
        let text_color = if disabled {
            theme.colors.text.muted
        } else if active && !ghost {
            theme.colors.accent.text
        } else {
            theme.colors.text.primary
        };
        let has_label = label.is_some();
        let accessible = accessibility_label
            .or_else(|| label.clone())
            .or_else(|| placeholder.clone())
            .unwrap_or_else(|| SharedString::from("Select"));
        let text = label.or(placeholder);
        let height = scaled(
            if ghost {
                metrics.button_height
            } else {
                metrics.input_height
            },
            cx,
        );
        let padding_x = scaled(
            if ghost {
                metrics.button_padding_x
            } else {
                metrics.input_padding_x
            },
            cx,
        );
        let gap = scaled(metrics.gap, cx);
        let icon_size = scaled(metrics.icon, cx);
        let hover_border = theme.border_strong();
        let accent_border = theme.colors.accent.default;
        let disabled_opacity = theme.style.disabled_opacity();
        let ring = if ghost {
            theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel)
        } else {
            focus_field.focus_ring.clone()
        };
        let angle = motion::transition(
            (id.clone(), "select-trigger-chevron"),
            select_trigger_chevron_rotation(open),
            if window.is_window_active() {
                MotionDuration::Normal
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        );
        let caller_style = std::mem::take(base.style());
        let label_color = if disabled || !has_label {
            theme.colors.text.muted
        } else if active && !ghost {
            theme.colors.accent.text
        } else {
            theme.colors.text.primary
        };
        let label_role = if ghost {
            TypographyRole::Button
        } else {
            TypographyRole::Control
        };
        let mut content = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(gap)
            .when_some(icon, |row, icon| {
                row.child(icon.with_size(Size::Size(icon_size)).flex_shrink_0())
            });
        if let Some(text) = text {
            let label = div().flex_1().truncate();
            let label = if ghost {
                label.min_w_0()
            } else {
                label.min_w(scaled(metrics.text * 4., cx))
            };
            content = content.child(
                typography(label, label_role, size, cx)
                    .text_color(label_color)
                    .child(text),
            );
        }
        let content = content.child(
            Icon::new(concept(Concept::Collapse))
                .with_size(Size::Size(icon_size))
                .flex_shrink_0()
                .rotate(radians(angle))
                .text_color(if disabled {
                    theme.colors.text.muted
                } else {
                    theme.colors.text.secondary
                }),
        );
        let button = base
            .disabled(disabled)
            .selected(selected || open)
            .accessibility_label(accessible)
            .aria_expanded(open)
            .when_some(focus, |button, focus| button.track_focus(&focus))
            .h(height)
            .px(padding_x)
            .gap(gap)
            .rounded(theme.style.radius.md)
            .border(border_width)
            .border_color(border_color)
            .bg(background)
            .text_color(text_color)
            .cursor_default()
            .focus_visible(move |style| style.shadow(ring.clone()))
            .when(!disabled && !invalid, move |button| {
                if ghost {
                    button
                        .hover(move |style| {
                            style.bg(if active { selected_hover } else { hover_overlay })
                        })
                        .active(move |style| {
                            style.bg(if active { selected_pressed } else { pressed_overlay })
                        })
                } else if field_focus_clear {
                    button.hover(move |style| style)
                } else {
                    button.hover(move |style| {
                        style.border_color(if active { accent_border } else { hover_border })
                    })
                }
            })
            .when(ghost && disabled, move |button| {
                button.opacity(disabled_opacity)
            })
            .child(content)
            .when_some(tooltip, |button, tooltip| {
                button.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            });
        button.refine_style(&caller_style)
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::input::InputState;
    use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
    use gpui_kit::component::{Disableable as _, Root, Selectable as _, Size};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
        ParentElement as _, Pixels, Render, Role, Styled as _, TestAppContext, Window, div, point,
        px,
    };
    use theme::{AppTheme, FocusRingPlacement, Interaction, ThemePreference, ThemeRegistry};

    use super::{
        CheckboxField, FieldFrameState, InputField, NumberField, SelectTrigger, SwitchField,
        checkbox_field_metrics, chip_opacity, field_frame_style, filter_chip_colors,
        select_trigger_chevron_rotation, switch_field_metrics, toggle_chip_colors,
    };

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    #[test]
    fn field_frame_states_use_theme_tokens() {
        let theme = theme();
        let rest = field_frame_style(
            &theme,
            FieldFrameState {
                focused: false,
                invalid: false,
                disabled: false,
            },
        );
        assert_eq!(rest.background, theme.colors.surface.sunken);
        assert_eq!(rest.border_width, theme.style.border.width);
        assert_eq!(rest.border_color, theme.border_control());
        assert!(rest.focus_ring.is_empty());

        let focused = field_frame_style(
            &theme,
            FieldFrameState {
                focused: true,
                invalid: false,
                disabled: false,
            },
        );
        assert_eq!(
            focused.focus_ring,
            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken)
        );
        assert_eq!(focused.border_color, theme.transparent());

        let invalid = field_frame_style(
            &theme,
            FieldFrameState {
                focused: false,
                invalid: true,
                disabled: false,
            },
        );
        assert_eq!(invalid.border_color, theme.colors.status.danger);

        let disabled = field_frame_style(
            &theme,
            FieldFrameState {
                focused: true,
                invalid: false,
                disabled: true,
            },
        );
        assert_eq!(
            disabled.background,
            theme.state_layer(theme.colors.surface.sunken, Interaction::Hover)
        );
        assert_eq!(disabled.border_width, Pixels::ZERO);
        assert!(disabled.focus_ring.is_empty());
    }

    #[test]
    fn select_field_frame_uses_single_focus_ring_and_disabled_fill() {
        let theme = theme();
        let focus = field_frame_style(
            &theme,
            FieldFrameState {
                focused: true,
                invalid: false,
                disabled: false,
            },
        );
        assert_eq!(focus.focus_ring.len(), 1);
        assert_eq!(
            focus.focus_ring,
            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken)
        );
        let disabled = field_frame_style(
            &theme,
            FieldFrameState {
                focused: true,
                invalid: false,
                disabled: true,
            },
        );
        assert_eq!(
            disabled.background,
            theme.state_layer(theme.colors.surface.sunken, Interaction::Hover)
        );
        assert_eq!(disabled.border_width, Pixels::ZERO);
        assert!(disabled.focus_ring.is_empty());
    }

    #[test]
    fn checkbox_field_metrics_follow_size_tokens() {
        let theme = theme();
        let metrics = checkbox_field_metrics(&theme.style, Size::Medium);
        assert_eq!(metrics.indicator, px(16.));
        assert_eq!(metrics.icon, px(12.));
        assert_eq!(metrics.gap, px(8.));
        assert!(metrics.hit >= px(32.));
    }

    #[test]
    fn switch_field_metrics_follow_size_tokens() {
        let theme = theme();
        let metrics = switch_field_metrics(&theme.style, Size::Medium);
        assert_eq!(metrics.width, px(36.));
        assert_eq!(metrics.height, px(20.));
        assert_eq!(metrics.thumb, px(16.));
        assert_eq!(metrics.hit, px(32.));
    }

    #[test]
    fn chip_states_use_theme_tokens() {
        let theme = theme();
        let selected = filter_chip_colors(&theme, true);
        assert_eq!(selected.background, theme.colors.accent.subtle);
        assert_eq!(selected.border, theme.colors.accent.default);
        assert_eq!(selected.text, theme.colors.text.primary);
        let unselected = filter_chip_colors(&theme, false);
        assert_eq!(unselected.background, theme.colors.surface.raised);
        assert_eq!(unselected.border, theme.colors.border.subtle);
        assert_eq!(unselected.text, theme.colors.text.secondary);

        let selected = toggle_chip_colors(&theme, true);
        assert_eq!(selected.background, theme.colors.state.selected);
        assert_eq!(selected.border, theme.colors.accent.default);
        assert_eq!(selected.text, theme.colors.text.primary);
        let unselected = toggle_chip_colors(&theme, false);
        assert_eq!(unselected.background, theme.colors.surface.raised);
        assert_eq!(unselected.border, theme.colors.border.subtle);
        assert_eq!(unselected.text, theme.colors.text.secondary);

        assert_eq!(chip_opacity(&theme, true), theme.style.disabled_opacity());
        assert_eq!(chip_opacity(&theme, false), 1.);
    }

    struct ReadOnlyHost;

    impl Render for ReadOnlyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .child(InputField::read_only_value("Static value").aria_label("Static value"))
        }
    }

    #[gpui_kit::test]
    fn read_only_input_field_is_not_focusable(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| ReadOnlyHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let value = window.find_by_label("Static value");
            assert!(value.visible());
            assert_eq!(value.bounds().size.height, px(32.));
            window.focus_next(cx);
            window.render_frame(cx);
            assert!(window.focused(cx).is_none());
        });
    }

    struct ReadOnlyStateHost(Entity<InputState>);

    impl Render for ReadOnlyStateHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(300.)).child(
                InputField::new(&self.0)
                    .read_only(true)
                    .aria_label("Read-only field"),
            )
        }
    }

    #[gpui_kit::test]
    fn read_only_input_state_field_skips_focus_traversal(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            ReadOnlyStateHost(cx.new(|cx| InputState::new(window, cx).default_value("Locked")))
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert!(window.focused(cx).is_none());
            let field = window.find_by_label("Read-only field");
            assert!(field.visible());
            assert_eq!(field.bounds().size.height, px(32.));
        });
    }

    struct CheckboxHost {
        checked: Rc<Cell<bool>>,
        changes: Rc<Cell<usize>>,
    }

    impl Render for CheckboxHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let checked = self.checked.get();
            let value = self.checked.clone();
            let changes = self.changes.clone();
            div().w(px(240.)).child(
                CheckboxField::new("checkbox-field", checked)
                    .label("Enable auto-save")
                    .accessibility_label("Enable auto-save")
                    .on_change(move |next, _, _| {
                        value.set(*next);
                        changes.set(changes.get() + 1);
                    }),
            )
        }
    }

    #[gpui_kit::test]
    fn checkbox_field_label_click_toggles_once(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let checked = Rc::new(Cell::new(false));
        let changes = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| CheckboxHost {
            checked: checked.clone(),
            changes: changes.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("checkbox-field", cx);
        });
        assert_eq!(changes.get(), 1);
        assert!(checked.get());
    }

    struct SwitchHost {
        checked: Rc<Cell<bool>>,
        changes: Rc<Cell<usize>>,
    }

    impl Render for SwitchHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let checked = self.checked.get();
            let value = self.checked.clone();
            let changes = self.changes.clone();
            div().w(px(280.)).child(
                SwitchField::new("switch-field", checked)
                    .label("Enable feature")
                    .description("Show the feature across the workspace.")
                    .on_change(move |next, _, _| {
                        value.set(*next);
                        changes.set(changes.get() + 1);
                    }),
            )
        }
    }

    #[gpui_kit::test]
    fn switch_field_label_click_and_space_toggle_once(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let checked = Rc::new(Cell::new(false));
        let changes = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| SwitchHost {
            checked: checked.clone(),
            changes: changes.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click_at("switch-field", point(px(8.), px(16.)), cx);
        });
        assert_eq!(changes.get(), 1);
        assert!(checked.get());
        window.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("space", cx);
        });
        assert_eq!(changes.get(), 2);
        assert!(!checked.get());
    }

    struct NumberHost(Entity<InputState>);

    impl Render for NumberHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .w(px(220.))
                    .debug_selector(|| "number-probe".into())
                    .child(
                        NumberField::new(&self.0)
                            .suffix("kg")
                            .aria_label("Batch size"),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn number_field_uses_medium_height_and_shows_suffix(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            NumberHost(cx.new(|cx| InputState::new(window, cx).default_value("12")))
        });
        window.update(|window, cx| window.render_frame(cx));
        let probe = window.debug_bounds("number-probe").expect("number probe");
        assert_eq!(probe.size.height, px(32.));
        assert!(window.debug_bounds("number-field-suffix").is_some());
    }

    struct InputPrefixHost(Entity<InputState>);

    impl Render for InputPrefixHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .w(px(300.))
                    .debug_selector(|| "input-prefix-probe".into())
                    .child(
                        InputField::new(&self.0)
                            .prefix(
                                div()
                                    .debug_selector(|| "input-field-prefix".into())
                                    .child("$"),
                            )
                            .aria_label("Amount"),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn input_field_prefix_sits_inside_the_field_frame(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            InputPrefixHost(cx.new(|cx| InputState::new(window, cx).default_value("12")))
        });
        window.update(|window, cx| window.render_frame(cx));
        let probe = window
            .debug_bounds("input-prefix-probe")
            .expect("input prefix probe");
        let prefix = window
            .debug_bounds("input-field-prefix")
            .expect("input field prefix");
        assert_eq!(probe.size.height, px(32.));
        assert!(prefix.left() >= probe.left());
        assert!(prefix.right() <= probe.right());
        assert!(prefix.top() >= probe.top());
        assert!(prefix.bottom() <= probe.bottom());
    }

    struct SelectTriggerHost;

    impl Render for SelectTriggerHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(240.)).child(
                SelectTrigger::new("select-trigger")
                    .label("Precision")
                    .accessibility_label("Choose style"),
            )
        }
    }

    struct IconOnlySelectTriggerHost;

    impl Render for IconOnlySelectTriggerHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(
                SelectTrigger::new("select-trigger-icon-only")
                    .icon(gpui_kit::component::Icon::new(
                        gpui_kit::component::IconName::Plus,
                    ))
                    .accessibility_label("Choose icon"),
            )
        }
    }

    #[gpui_kit::test]
    fn icon_only_select_trigger_keeps_its_height_and_accessible_label(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| IconOnlySelectTriggerHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let trigger = window.find_by_label("Choose icon");
            assert_eq!(trigger.role(), Some(Role::Button));
            assert_eq!(trigger.bounds().size.height, px(32.));
        });
    }

    #[gpui_kit::test]
    fn select_trigger_uses_medium_height_and_field_tokens(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| SelectTriggerHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let trigger = window.find_by_label("Choose style");
            assert_eq!(trigger.bounds().size.height, px(32.));
        });
        let theme = theme();
        let frame = field_frame_style(
            &theme,
            FieldFrameState {
                focused: true,
                invalid: false,
                disabled: false,
            },
        );
        assert_eq!(frame.border_width, theme.style.border.width);
        assert_eq!(frame.border_color, theme.transparent());
        assert_eq!(
            frame.focus_ring,
            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken)
        );
        assert_eq!(frame.focus_ring.len(), 1);
        assert_eq!(select_trigger_chevron_rotation(false), 0.);
        assert_eq!(select_trigger_chevron_rotation(true), std::f32::consts::PI);
    }

    struct SelectMenuHost {
        selected: Rc<Cell<bool>>,
        disabled: bool,
    }

    impl Render for SelectMenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selected = self.selected.clone();
            div().size_full().child(
                SelectTrigger::new("select-menu")
                    .label("Current")
                    .accessibility_label("Choose option")
                    .disabled(self.disabled)
                    .dropdown_menu(move |menu, _, _| {
                        let selected = selected.clone();
                        menu.item(
                            PopupMenuItem::new("Option")
                                .on_click(move |_, _, _| selected.set(true)),
                        )
                    }),
            )
        }
    }

    #[gpui_kit::test]
    fn select_trigger_menu_opens_and_selects(cx: &mut TestAppContext) {
        cx.update(install_theme);
        cx.update(|cx| cx.set_reduce_motion(true));
        let selected = Rc::new(Cell::new(false));
        let host_selected = selected.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            Root::new(
                cx.new(move |_| SelectMenuHost {
                    selected: host_selected,
                    disabled: false,
                }),
                window,
                cx,
            )
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let trigger = window.find_by_label("Choose option");
            assert_eq!(trigger.role(), Some(Role::Button));
            window.click("select-menu", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .within("popup-menu")
                    .try_find_by_label("Option")
                    .is_some()
            );
            window.press("down", cx);
            window.press("enter", cx);
        });
        assert!(selected.get());
    }

    #[gpui_kit::test]
    fn disabled_select_trigger_does_not_open(cx: &mut TestAppContext) {
        cx.update(install_theme);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_, window) = cx.add_window_view(|window, cx| {
            Root::new(
                cx.new(|_| SelectMenuHost {
                    selected: Rc::new(Cell::new(false)),
                    disabled: true,
                }),
                window,
                cx,
            )
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("select-menu", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_none());
        });
    }

    #[test]
    fn select_trigger_keeps_open_and_selected_state_independent() {
        let trigger = SelectTrigger::new("select-state").selected(true);
        assert!(trigger.is_selected());
        assert!(!trigger.is_open());
        let trigger = trigger.open(true);
        assert!(trigger.is_open());
        assert!(trigger.is_selected());
    }
}
