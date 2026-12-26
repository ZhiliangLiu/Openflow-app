use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::base::{Scrollbar, ScrollbarMode, h_flex, v_flex};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Category, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt as _, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::media::viewer::MediaViewer;
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, EmptyState, EmptyStateVariant, Field, FieldRow, IconButton, InlineAlert,
    InputField, SectionHeader, SelectField, StatusBadge, StatusDot, StatusTone, SwitchField,
    TextareaField, action_button, typography,
};
use crate::i18n::{LocalizedError, localize_error};
use crate::settings::{SettingsChoice, choice_select};
use crate::state::AppState;

pub const MAX_UI_TREE_NODES: usize = 512;
pub const MAX_UI_TREE_DEPTH: usize = 16;
pub const MAX_PLUGIN_NODE_MENU_ACTIONS: usize = 11;
const DEFAULT_MULTILINE_ROWS: usize = 3;

pub(crate) fn plugin_inventory_generation(
    handle: &app::AppHandle,
    plugin: &app::PluginId,
) -> Result<app::PluginGeneration, app::AppError> {
    let inventory = handle.plugin_inventory()?;
    if inventory
        .plugins()
        .iter()
        .any(|installed| installed.plugin() == plugin)
    {
        Ok(inventory.generation())
    } else {
        Err(app::AppError::new(app::ErrorCode::from_static(
            "app.not_found",
        )))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTreeValidationError {
    EmptyTree,
    TooManyNodes,
    TooDeep,
    DuplicateComponentId,
    MissingLabel,
    MissingAccessibleName,
    InvalidProgress,
    MultiplePrimaryButtons,
}

#[derive(Clone, Debug, Default)]
pub struct PluginDialogState {
    pub submitting: bool,
    pub error: Option<LocalizedError>,
}

#[derive(Clone)]
pub struct PluginUiEventDraft {
    pub component: app::UiId,
    pub kind: app::UiEventKind,
    pub value: app::UiEventValue,
}

pub type PluginUiEventSink = Rc<dyn Fn(PluginUiEventDraft, &mut Window, &mut App)>;

pub type PluginTextResolver<'a> = &'a dyn Fn(&str) -> Option<SharedString>;

pub fn validate_ui_tree(tree: &app::UiTree) -> Result<(), UiTreeValidationError> {
    let mut state = ValidationState::default();
    validate_node(tree.root(), 1, &mut state)
}

#[derive(Default)]
struct ValidationState {
    nodes: usize,
    ids: HashSet<String>,
    primary_buttons: usize,
}

fn validate_node(
    node: &app::UiNode,
    depth: usize,
    state: &mut ValidationState,
) -> Result<(), UiTreeValidationError> {
    if depth > MAX_UI_TREE_DEPTH {
        return Err(UiTreeValidationError::TooDeep);
    }
    state.nodes = state.nodes.saturating_add(1);
    if state.nodes > MAX_UI_TREE_NODES {
        return Err(UiTreeValidationError::TooManyNodes);
    }
    if !state.ids.insert(node.id().as_str().to_owned()) {
        return Err(UiTreeValidationError::DuplicateComponentId);
    }
    match node.content() {
        app::UiContent::Column { children, .. }
        | app::UiContent::Row { children, .. }
        | app::UiContent::List { children, .. } => {
            for child in children {
                validate_node(child, depth + 1, state)?;
            }
        }
        app::UiContent::Heading
        | app::UiContent::Text
        | app::UiContent::Badge { .. }
        | app::UiContent::Callout { .. } => {
            if node.label_key().is_none() && node.text().is_none() {
                return Err(UiTreeValidationError::MissingLabel);
            }
        }
        app::UiContent::Button { variant, .. } => {
            if node.label_key().is_none() {
                return Err(UiTreeValidationError::MissingLabel);
            }
            if node.a11y_key().is_none() {
                return Err(UiTreeValidationError::MissingAccessibleName);
            }
            if *variant == app::UiButtonVariant::Primary {
                state.primary_buttons = state.primary_buttons.saturating_add(1);
                if state.primary_buttons > 1 {
                    return Err(UiTreeValidationError::MultiplePrimaryButtons);
                }
            }
        }
        app::UiContent::Switch { .. }
        | app::UiContent::TextInput { .. }
        | app::UiContent::Select { .. } => {
            if node.label_key().is_none() {
                return Err(UiTreeValidationError::MissingLabel);
            }
            if node.a11y_key().is_none() {
                return Err(UiTreeValidationError::MissingAccessibleName);
            }
        }
        app::UiContent::Divider => {}
        app::UiContent::Progress { value } => {
            if let Some(value) = value
                && (!value.is_finite() || !(0.0..=1.0).contains(value))
            {
                return Err(UiTreeValidationError::InvalidProgress);
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn collect_text_inputs(tree: &app::UiTree) -> Vec<(&app::UiId, &str, bool)> {
    let mut inputs = Vec::new();
    collect_text_inputs_from(tree.root(), &mut inputs);
    inputs
}

fn collect_text_inputs_from<'a>(
    node: &'a app::UiNode,
    inputs: &mut Vec<(&'a app::UiId, &'a str, bool)>,
) {
    match node.content() {
        app::UiContent::Column { children, .. }
        | app::UiContent::Row { children, .. }
        | app::UiContent::List { children, .. } => {
            for child in children {
                collect_text_inputs_from(child, inputs);
            }
        }
        app::UiContent::TextInput {
            value, disabled, ..
        } => {
            inputs.push((node.id(), value.as_str(), *disabled));
        }
        _ => {}
    }
}

pub fn ui_tree_text_is_resolved(tree: &app::UiTree, resolve: PluginTextResolver<'_>) -> bool {
    node_text_is_resolved(tree.root(), resolve)
}

fn node_text_is_resolved(node: &app::UiNode, resolve: PluginTextResolver<'_>) -> bool {
    if node.label_key().is_some_and(|key| resolve(key).is_none()) {
        return false;
    }
    if node.a11y_key().is_some_and(|key| resolve(key).is_none()) {
        return false;
    }
    match node.content() {
        app::UiContent::Column { children, .. } | app::UiContent::Row { children, .. } => children
            .iter()
            .all(|child| node_text_is_resolved(child, resolve)),
        app::UiContent::List { empty_key, children } => {
            resolve(empty_key).is_some()
                && children
                    .iter()
                    .all(|child| node_text_is_resolved(child, resolve))
        }
        app::UiContent::Select { options, .. } => options.iter().all(|option| {
            option
                .label_key()
                .is_none_or(|key| resolve(key).is_some())
        }),
        _ => true,
    }
}

pub fn scoped_element_id(prefix: &'static str, plugin: &app::PluginId) -> ElementId {
    ElementId::NamedChild(
        Arc::new(ElementId::Name(prefix.into())),
        plugin.as_str().to_owned().into(),
    )
}

pub fn node_element_id(plugin: &app::PluginId, node: &app::UiId) -> ElementId {
    ElementId::NamedChild(
        Arc::new(scoped_element_id("plugin-ui", plugin)),
        node.as_str().to_owned().into(),
    )
}

pub type PluginDialogHandler = Rc<dyn Fn(&mut Window, &mut App)>;
pub type PluginNodeActionHandler = Rc<dyn Fn(&app::PluginNodeAction, &mut Window, &mut App)>;

#[expect(
    clippy::too_many_arguments,
    reason = "rendering a plugin tree threads one shared context through recursion"
)]
pub fn render_ui_tree(
    plugin: &app::PluginId,
    tree: &app::UiTree,
    snapshot_sequence: u64,
    inputs: &HashMap<String, Entity<InputState>>,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
    resolve: PluginTextResolver<'_>,
    on_event: PluginUiEventSink,
) -> AnyElement {
    render_node(
        plugin,
        tree.root(),
        snapshot_sequence,
        inputs,
        enabled,
        false,
        window,
        cx,
        resolve,
        &on_event,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "rendering a plugin tree threads one shared context through recursion"
)]
fn render_node(
    plugin: &app::PluginId,
    node: &app::UiNode,
    snapshot_sequence: u64,
    inputs: &HashMap<String, Entity<InputState>>,
    enabled: bool,
    in_row: bool,
    window: &mut Window,
    cx: &mut App,
    resolve: PluginTextResolver<'_>,
    on_event: &PluginUiEventSink,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    match node.content() {
        app::UiContent::Column {
            spacing,
            alignment,
            children,
        } => {
            let mut column = v_flex().w_full().min_w_0().gap(spacing_value(*spacing, cx));
            column = match alignment {
                app::UiAlignment::Start => column.items_start(),
                app::UiAlignment::Center => column.items_center(),
                app::UiAlignment::End => column.items_end(),
            };
            for child in children {
                column = column.child(render_node(
                    plugin, child, snapshot_sequence, inputs, enabled, false, window, cx, resolve, on_event,
                ));
            }
            column.into_any_element()
        }
        app::UiContent::Row {
            spacing,
            alignment,
            children,
        } => {
            let mut row = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .flex_wrap()
                .gap(spacing_value(*spacing, cx));
            row = match alignment {
                app::UiAlignment::Start => row.justify_start(),
                app::UiAlignment::Center => row.justify_center(),
                app::UiAlignment::End => row.justify_end(),
            };
            for child in children {
                row = row.child(render_node(
                    plugin, child, snapshot_sequence, inputs, enabled, true, window, cx, resolve, on_event,
                ));
            }
            row.into_any_element()
        }
        app::UiContent::Heading => div()
            .w_full()
            .min_w_0()
            .child(SectionHeader::new(resolve_node_text(node, resolve)))
            .into_any_element(),
        app::UiContent::Text => typography(
            div()
                .min_w_0()
                .when(in_row, |text| text.flex_1())
                .whitespace_normal(),
            TypographyRole::Body,
            size,
            cx,
        )
        .text_color(theme.colors.text.primary)
        .child(resolve_node_text(node, resolve))
        .into_any_element(),
        app::UiContent::Divider => div()
            .w_full()
            .child(Separator::horizontal().w_full())
            .into_any_element(),
        app::UiContent::Badge { tone } => h_flex()
            .min_w_0()
            .child(
                StatusBadge::new(tone_value(*tone), resolve_node_text(node, resolve))
                    .id(node_element_id(plugin, node.id())),
            )
            .into_any_element(),
        app::UiContent::Callout { tone } => InlineAlert::new(
            node_element_id(plugin, node.id()),
            resolve_node_text(node, resolve),
        )
        .tone(tone_value(*tone))
        .into_any_element(),
        app::UiContent::Button { variant, disabled } => {
            let label = resolve_label(node.label_key(), resolve);
            let a11y = resolve_label(node.a11y_key(), resolve);
            let id = node_element_id(plugin, node.id());
            let mut button = action_button(id, enabled && !disabled, cx)
                .label(label.clone())
                .accessibility_label(a11y);
            button = match variant {
                app::UiButtonVariant::Primary => button.primary(),
                app::UiButtonVariant::Secondary => button,
                app::UiButtonVariant::Danger => button.danger(),
            };
            if *disabled {
                button = button.tooltip(t!("plugins.ui.disabled"));
            }
            let drafter = event_drafter(node.id().clone(), app::UiEventKind::Click);
            let sink = on_event.clone();
            button
                .on_click(move |_, window, cx| {
                    sink(drafter(app::UiEventValue::Null), window, cx);
                })
                .into_any_element()
        }
        app::UiContent::Switch { value, disabled } => {
            let label = resolve_label(node.label_key(), resolve);
            let a11y = resolve_label(node.a11y_key(), resolve);
            let drafter = event_drafter(node.id().clone(), app::UiEventKind::Commit);
            let sink = on_event.clone();
            SwitchField::new(node_element_id(plugin, node.id()), *value)
                .label(label)
                .accessibility_label(a11y)
                .divider(false)
                .disabled(!(enabled && !disabled))
                .when(in_row, |switch| switch.w_auto().flex_shrink_0())
                .on_change(move |checked, window, cx| {
                    sink(drafter(app::UiEventValue::Bool(*checked)), window, cx);
                })
                .into_any_element()
        }
        app::UiContent::TextInput {
            value,
            disabled,
            placeholder_key,
            multiline,
            rows,
        } => {
            let label = resolve_label(node.label_key(), resolve);
            let a11y = resolve_label(node.a11y_key(), resolve);
            if *multiline {
                let placeholder = placeholder_key
                    .as_deref()
                    .map(|key| resolve_label(Some(key), resolve))
                    .unwrap_or_default();
                render_multiline_text_input(
                    plugin,
                    node,
                    label,
                    a11y,
                    value.as_str(),
                    placeholder,
                    *disabled,
                    rows.unwrap_or(DEFAULT_MULTILINE_ROWS),
                    enabled,
                    in_row,
                    snapshot_sequence,
                    window,
                    cx,
                    on_event,
                )
            } else {
                let Some(input) = inputs.get(node.id().as_str()) else {
                    return div().into_any_element();
                };
                let field = Field::new(label).child(
                    InputField::new(input)
                        .disabled(!(enabled && !disabled))
                        .aria_label(a11y),
                );
                if in_row {
                    div().flex_1().min_w_0().child(field).into_any_element()
                } else {
                    field.into_any_element()
                }
            }
        }
        app::UiContent::Select {
            value,
            options,
            disabled,
        } => {
            let label = resolve_label(node.label_key(), resolve);
            let a11y = resolve_label(node.a11y_key(), resolve);
            let mut selected_index = None;
            let choices = options
                .iter()
                .enumerate()
                .map(|(index, option)| {
                    let value_text = option.value().to_owned();
                    if value_text.as_str() == value.as_str() {
                        selected_index = Some(index);
                    }
                    let label_text = match option.text() {
                        Some(text) => SharedString::from(text.to_owned()),
                        None => resolve_label(option.label_key(), resolve),
                    };
                    SettingsChoice::new(label_text, value_text)
                })
                .collect::<Vec<_>>();
            render_select_input(
                plugin,
                node,
                label,
                a11y,
                value.as_str(),
                choices,
                selected_index,
                *disabled,
                enabled,
                in_row,
                snapshot_sequence,
                window,
                cx,
                on_event,
            )
        }
        app::UiContent::List { empty_key, children } => {
            if children.is_empty() {
                EmptyState::new(
                    node_element_id(plugin, node.id()),
                    Icon::new(concept(Concept::Document)),
                    resolve_label(Some(empty_key.as_str()), resolve),
                )
                .variant(EmptyStateVariant::Inline)
                .into_any_element()
            } else {
                let mut list = v_flex()
                    .id(node_element_id(plugin, node.id()))
                    .test_support()
                    .w_full()
                    .min_w_0();
                for (index, child) in children.iter().enumerate() {
                    list = list.child(render_node(
                        plugin, child, snapshot_sequence, inputs, enabled, false, window, cx, resolve, on_event,
                    ));
                    if index + 1 < children.len() {
                        list = list.child(
                            div()
                                .w_full()
                                .border_b(theme.style.border.divider_width)
                                .border_color(theme.border_hairline()),
                        );
                    }
                }
                list.into_any_element()
            }
        }
        app::UiContent::Progress { value } => {
            let mut progress = Progress::new(node_element_id(plugin, node.id()));
            progress = match value {
                Some(value) => progress.value((*value as f32) * 100.0),
                None => progress.loading(true),
            };
            if let Some(label) = node.label_key() {
                progress = progress.accessibility_label(resolve_label(Some(label), resolve));
            }
            h_flex()
                .w_full()
                .min_w_0()
                .child(progress)
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

struct PluginTextareaState {
    state: Entity<TextareaState>,
    placeholder: SharedString,
    rows: usize,
    tree_value: String,
    last_emitted: Option<String>,
    snapshot_sequence: u64,
    component: app::UiId,
    sink: PluginUiEventSink,
    _subscription: Subscription,
}

struct PluginSelectState {
    state: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    options: Vec<SettingsChoice<String>>,
    tree_value: String,
    last_emitted: Option<String>,
    snapshot_sequence: u64,
    component: app::UiId,
    sink: PluginUiEventSink,
    _subscription: Subscription,
    _observe: Subscription,
}

#[expect(
    clippy::too_many_arguments,
    reason = "rendering a plugin tree threads one shared context through recursion"
)]
fn render_multiline_text_input(
    plugin: &app::PluginId,
    node: &app::UiNode,
    label: SharedString,
    a11y: SharedString,
    value: &str,
    placeholder: SharedString,
    disabled: bool,
    rows: usize,
    enabled: bool,
    in_row: bool,
    snapshot_sequence: u64,
    window: &mut Window,
    cx: &mut App,
    on_event: &PluginUiEventSink,
) -> AnyElement {
    let key = ElementId::NamedChild(
        Arc::new(node_element_id(plugin, node.id())),
        "textarea-state".into(),
    );
    let initial_value = value.to_owned();
    let initial_placeholder = placeholder.clone();
    let initial_tree_value = initial_value.clone();
    let component = node.id().clone();
    let sink = on_event.clone();
    let holder = window.use_keyed_state(key, cx, move |window, cx| {
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(rows)
                .placeholder(initial_placeholder.clone())
                .default_value(SharedString::from(initial_value))
        });
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |holder: &mut PluginTextareaState,
                  _: &Entity<TextareaState>,
                  event: &InputEvent,
                  window: &mut Window,
                  cx: &mut Context<PluginTextareaState>| {
                match event {
                    InputEvent::PressEnter { secondary: true, .. } | InputEvent::Blur => {
                        commit_multiline_input(holder, window, cx);
                    }
                    InputEvent::Change => holder.last_emitted = None,
                    InputEvent::Focus | InputEvent::PressEnter { .. } => {}
                }
                cx.notify();
            },
        );
        PluginTextareaState {
            state,
            placeholder: initial_placeholder,
            rows,
            tree_value: initial_tree_value,
            last_emitted: None,
            snapshot_sequence,
            component,
            sink,
            _subscription: subscription,
        }
    });
    let state = holder.read(cx).state.clone();
    let (tree_value, current_rows, current_placeholder, snapshot_changed) = {
        let holder = holder.read(cx);
        (
            holder.tree_value.clone(),
            holder.rows,
            holder.placeholder.clone(),
            holder.snapshot_sequence != snapshot_sequence,
        )
    };
    let next_value = (snapshot_changed || tree_value.as_str() != value).then(|| value.to_owned());
    let next_rows = (current_rows != rows).then_some(rows);
    let next_placeholder = (current_placeholder != placeholder).then(|| placeholder.clone());
    let mut container = div()
        .min_w_0()
        .when(in_row, |container| container.flex_1())
        .when(!in_row, |container| container.w_full());
    if snapshot_changed || next_value.is_some() || next_rows.is_some() || next_placeholder.is_some()
    {
        let sync_holder = holder.clone();
        let sync_state = state.clone();
        container = container.on_children_prepainted(move |_, window, cx| {
            let holder = sync_holder.clone();
            let state = sync_state.clone();
            let next_value = next_value.clone();
            let next_placeholder = next_placeholder.clone();
            window.defer(cx, move |window, cx| {
                apply_textarea_sync(
                    holder,
                    state,
                    next_value,
                    next_rows,
                    next_placeholder,
                    snapshot_sequence,
                    window,
                    cx,
                );
            });
        });
    }
    let theme = cx.global::<AppTheme>().clone();
    let style = &theme.style;
    let line = style
        .typography(TypographyRole::Multiline, style.default_size)
        .line_height
        * crate::design::text_scale(cx);
    let height = line * rows as f32 + crate::design::scaled(style.space.control_gap, cx) * 2.;
    container
        .id(node_element_id(plugin, node.id()))
        .test_support()
        .child(
            Field::new(label).child(
                TextareaField::new(&state)
                    .disabled(!(enabled && !disabled))
                    .aria_label(a11y)
                    .h(height),
            ),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "deferred form synchronization needs the holder, control state and snapshot context"
)]
fn apply_textarea_sync(
    holder: Entity<PluginTextareaState>,
    state: Entity<TextareaState>,
    next_value: Option<String>,
    next_rows: Option<usize>,
    next_placeholder: Option<SharedString>,
    snapshot_sequence: u64,
    window: &mut Window,
    cx: &mut App,
) {
    let snapshot_changed = holder.read(cx).snapshot_sequence != snapshot_sequence;
    let current_value = state.read(cx).value().to_string();
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let (value_changed, rows_changed, placeholder_changed, committed) = {
        let holder = holder.read(cx);
        (
            next_value
                .as_deref()
                .is_some_and(|value| holder.tree_value.as_str() != value),
            next_rows.is_some_and(|rows| holder.rows != rows),
            next_placeholder
                .as_ref()
                .is_some_and(|placeholder| &holder.placeholder != placeholder),
            snapshot_changed
                && holder.last_emitted.as_deref() == Some(current_value.as_str()),
        )
    };
    if !snapshot_changed && !value_changed && !rows_changed && !placeholder_changed {
        return;
    }
    holder.update(cx, |holder, _| {
        holder.snapshot_sequence = snapshot_sequence;
        if value_changed && let Some(value) = next_value.clone() {
            holder.tree_value = value;
            holder.last_emitted = None;
        } else if committed {
            holder.last_emitted = None;
        }
        if rows_changed && let Some(rows) = next_rows {
            holder.rows = rows;
        }
        if placeholder_changed && let Some(placeholder) = next_placeholder.clone() {
            holder.placeholder = placeholder;
        }
    });
    if rows_changed && let Some(rows) = next_rows {
        state.update(cx, |state, cx| state.set_rows(rows, cx));
    }
    if placeholder_changed && let Some(placeholder) = next_placeholder.clone() {
        state.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
    }
    if let Some(value) = next_value
        && current_value != value
        && (committed || (value_changed && !focused))
    {
        state.update(cx, |state, cx| state.set_value(value, window, cx));
    }
    holder.update(cx, |_, cx| cx.notify());
}

fn commit_multiline_input(
    holder: &mut PluginTextareaState,
    window: &mut Window,
    cx: &mut Context<PluginTextareaState>,
) {
    let value = {
        let state = holder.state.read(cx);
        if !state.is_editable() {
            return;
        }
        state.value().to_string()
    };
    if holder.tree_value == value || holder.last_emitted.as_deref() == Some(value.as_str()) {
        return;
    }
    holder.last_emitted = Some(value.clone());
    let draft = PluginUiEventDraft {
        component: holder.component.clone(),
        kind: app::UiEventKind::Commit,
        value: app::UiEventValue::Text(value),
    };
    (holder.sink)(draft, window, cx);
}

#[expect(
    clippy::too_many_arguments,
    reason = "rendering a plugin tree threads one shared context through recursion"
)]
fn render_select_input(
    plugin: &app::PluginId,
    node: &app::UiNode,
    label: SharedString,
    a11y: SharedString,
    value: &str,
    choices: Vec<SettingsChoice<String>>,
    selected_index: Option<usize>,
    disabled: bool,
    enabled: bool,
    in_row: bool,
    snapshot_sequence: u64,
    window: &mut Window,
    cx: &mut App,
    on_event: &PluginUiEventSink,
) -> AnyElement {
    let key = ElementId::NamedChild(
        Arc::new(node_element_id(plugin, node.id())),
        "select-state".into(),
    );
    let initial_choices = choices.clone();
    let initial_tree_value = value.to_owned();
    let component = node.id().clone();
    let sink = on_event.clone();
    let holder = window.use_keyed_state(key, cx, move |window, cx| {
        let state = choice_select(initial_choices.clone(), selected_index, window, cx);
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |holder: &mut PluginSelectState,
                  _: &Entity<SelectState<Vec<SettingsChoice<String>>>>,
                  event: &SelectEvent<Vec<SettingsChoice<String>>>,
                  window: &mut Window,
                  cx: &mut Context<PluginSelectState>| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    holder.last_emitted = Some(value.clone());
                    let draft = PluginUiEventDraft {
                        component: holder.component.clone(),
                        kind: app::UiEventKind::Commit,
                        value: app::UiEventValue::Text(value.clone()),
                    };
                    (holder.sink)(draft, window, cx);
                }
                cx.notify();
            },
        );
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        PluginSelectState {
            state,
            options: initial_choices,
            tree_value: initial_tree_value,
            last_emitted: None,
            snapshot_sequence,
            component,
            sink,
            _subscription: subscription,
            _observe: observe,
        }
    });
    let state = holder.read(cx).state.clone();
    let (current_options, current_tree_value, snapshot_changed) = {
        let holder = holder.read(cx);
        (
            holder.options.clone(),
            holder.tree_value.clone(),
            holder.snapshot_sequence != snapshot_sequence,
        )
    };
    let next_options = (current_options != choices).then_some(choices);
    let next_value =
        (snapshot_changed || current_tree_value.as_str() != value).then(|| value.to_owned());
    let mut container = div()
        .min_w_0()
        .when(in_row, |container| container.flex_1())
        .when(!in_row, |container| container.w_full());
    if snapshot_changed || next_options.is_some() || next_value.is_some() {
        let sync_holder = holder.clone();
        let sync_state = state.clone();
        container = container.on_children_prepainted(move |_, window, cx| {
            let holder = sync_holder.clone();
            let state = sync_state.clone();
            let next_options = next_options.clone();
            let next_value = next_value.clone();
            window.defer(cx, move |window, cx| {
                apply_select_sync(
                    holder,
                    state,
                    next_options,
                    next_value,
                    snapshot_sequence,
                    window,
                    cx,
                );
            });
        });
    }
    container
        .id(node_element_id(plugin, node.id()))
        .test_support()
        .child(
            Field::new(label).child(
                SelectField::new(&state)
                    .disabled(!(enabled && !disabled))
                    .accessibility_label(a11y)
                    .w_full(),
            ),
        )
        .into_any_element()
}

fn apply_select_sync(
    holder: Entity<PluginSelectState>,
    state: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    next_options: Option<Vec<SettingsChoice<String>>>,
    next_value: Option<String>,
    snapshot_sequence: u64,
    window: &mut Window,
    cx: &mut App,
) {
    let snapshot_changed = holder.read(cx).snapshot_sequence != snapshot_sequence;
    let current_value = state.read(cx).selected_value().cloned();
    let (options_changed, value_changed, committed) = {
        let holder = holder.read(cx);
        (
            next_options
                .as_ref()
                .is_some_and(|options| &holder.options != options),
            next_value
                .as_deref()
                .is_some_and(|value| holder.tree_value.as_str() != value),
            snapshot_changed
                && holder
                    .last_emitted
                    .as_deref()
                    .is_some_and(|emitted| current_value.as_deref() == Some(emitted)),
        )
    };
    if !snapshot_changed && !options_changed && !value_changed {
        return;
    }
    holder.update(cx, |holder, _| {
        holder.snapshot_sequence = snapshot_sequence;
        if options_changed && let Some(options) = next_options.clone() {
            holder.options = options;
        }
        if value_changed && let Some(value) = next_value.clone() {
            holder.tree_value = value;
            holder.last_emitted = None;
        } else if committed {
            holder.last_emitted = None;
        }
    });
    if options_changed && let Some(options) = next_options {
        state.update(cx, |state, cx| state.set_items(options, window, cx));
    }
    if let Some(value) = next_value
        && (value_changed || committed)
        && current_value.as_deref() != Some(value.as_str())
    {
        state.update(cx, |state, cx| state.set_selected_value(&value, window, cx));
    }
    holder.update(cx, |_, cx| cx.notify());
}

fn event_drafter(
    component: app::UiId,
    kind: app::UiEventKind,
) -> impl Fn(app::UiEventValue) -> PluginUiEventDraft {
    move |value| PluginUiEventDraft {
        component: component.clone(),
        kind,
        value,
    }
}

fn spacing_value(spacing: app::UiSpacing, cx: &App) -> Pixels {
    let space = &cx.global::<AppTheme>().style.space;
    match spacing {
        app::UiSpacing::Tight => space.control_gap,
        app::UiSpacing::Normal => space.section_gap,
        app::UiSpacing::Loose => space.section_gap * 2.0,
    }
}

fn tone_value(tone: app::UiTone) -> StatusTone {
    match tone {
        app::UiTone::Neutral => StatusTone::Neutral,
        app::UiTone::Success => StatusTone::Success,
        app::UiTone::Warning => StatusTone::Warning,
        app::UiTone::Danger => StatusTone::Danger,
    }
}

fn resolve_label(key: Option<&str>, resolve: PluginTextResolver<'_>) -> SharedString {
    let Some(key) = key else {
        return SharedString::default();
    };
    resolve(key).unwrap_or_default()
}

fn resolve_node_text(node: &app::UiNode, resolve: PluginTextResolver<'_>) -> SharedString {
    match node.text() {
        Some(text) => SharedString::from(text.to_owned()),
        None => resolve_label(node.label_key(), resolve),
    }
}

pub fn plugin_state_badge(plugin: &app::InstalledPlugin) -> StatusBadge {
    let badge = match plugin.status() {
        app::PluginRuntimeStatus::Active => {
            StatusBadge::new(StatusTone::Success, t!("plugins.state.active"))
        }
        app::PluginRuntimeStatus::Inactive => {
            StatusBadge::new(StatusTone::Neutral, t!("plugins.state.disabled"))
        }
        app::PluginRuntimeStatus::Faulted { .. } => {
            StatusBadge::new(StatusTone::Danger, t!("plugins.state.faulted"))
        }
        _ => StatusBadge::new(StatusTone::Warning, t!("plugins.state.unsupported")),
    };
    badge.id(scoped_element_id("plugin-state", plugin.plugin()))
}

pub(crate) fn plugin_summary_meta(plugin: &app::InstalledPlugin) -> SharedString {
    SharedString::from(
        t!(
            "plugins.card.meta",
            id = plugin.plugin().as_str(),
            version = plugin.version().to_string()
        )
        .into_owned(),
    )
}

pub(crate) fn plugin_summary_description(plugin: &app::InstalledPlugin) -> SharedString {
    if matches!(plugin.status(), app::PluginRuntimeStatus::Faulted { .. }) {
        let hint = t!("plugins.faulted.hint").into_owned();
        return SharedString::from(
            t!(
                "plugins.card.meta_faulted",
                id = plugin.plugin().as_str(),
                version = plugin.version().to_string(),
                hint = hint
            )
            .into_owned(),
        );
    }
    plugin_summary_meta(plugin)
}

pub(crate) fn plugin_faulted_hint(plugin: &app::InstalledPlugin) -> Option<SharedString> {
    matches!(plugin.status(), app::PluginRuntimeStatus::Faulted { .. })
        .then(|| SharedString::from(t!("plugins.faulted.hint").into_owned()))
}

pub(crate) fn sort_installed_plugins(plugins: &mut [app::InstalledPlugin]) {
    plugins.sort_by(|left, right| {
        left.name()
            .to_lowercase()
            .cmp(&right.name().to_lowercase())
            .then_with(|| left.plugin().cmp(right.plugin()))
    });
}

pub(crate) fn plugin_identity_line(plugin: &app::InstalledPlugin, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(
            Icon::new(concept(Concept::Plugins))
                .small()
                .flex_shrink_0()
                .text_color(theme.category(Category::Tool)),
        )
        .child(
            typography(
                div().flex_1().min_w_0().whitespace_normal(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(plugin_summary_meta(plugin)),
        )
        .into_any_element()
}

pub fn permission_element_id(token: &str) -> ElementId {
    ElementId::NamedChild(
        Arc::new(ElementId::Name("plugin-permission".into())),
        token.to_owned().into(),
    )
}

pub fn permission_rows(permissions: &[String], cx: &App) -> Vec<AnyElement> {
    let mut seen = HashSet::new();
    permissions
        .iter()
        .filter(|permission| seen.insert(permission.as_str()))
        .map(|permission| {
            permission_style_row(
                permission_element_id(permission),
                permission_text(permission),
                cx,
            )
        })
        .collect()
}

pub fn permission_text(permission: &str) -> SharedString {
    if let Some(origin) = permission.strip_prefix("network_origin:") {
        return t!("plugins.permission.network", origin = origin)
            .into_owned()
            .into();
    }
    if let Some(origin) = permission.strip_prefix("browser_control_origin:") {
        return t!("plugins.permission.browser_control", origin = origin)
            .into_owned()
            .into();
    }
    if let Some(origin) = permission.strip_prefix("browser_external_origin:") {
        return t!("plugins.permission.browser_external", origin = origin)
            .into_owned()
            .into();
    }
    if let Some(origin) = permission.strip_prefix("browser_signin_origin:") {
        return t!("plugins.permission.browser_signin", origin = origin)
            .into_owned()
            .into();
    }
    let label = match permission {
        "node_read" => t!("plugins.permission.node_read"),
        "node_status" => t!("plugins.permission.node_status"),
        "node_output" => t!("plugins.permission.node_output"),
        "node_write" => t!("plugins.permission.node_write"),
        "storage" => t!("plugins.permission.storage"),
        "assistant_prompt" => t!("plugins.permission.assistant_prompt"),
        "assistant_prompt_replace" => t!("plugins.permission.assistant_prompt_replace"),
        "assistant_input" => t!("plugins.permission.assistant_input"),
        "assistant_observe" => t!("plugins.permission.assistant_observe"),
        "assistant_tools" => t!("plugins.permission.assistant_tools"),
        "assistant_commands" => t!("plugins.permission.assistant_commands"),
        "assistant_step" => t!("plugins.permission.assistant_step"),
        "assistant_request_view" => t!("plugins.permission.assistant_request_view"),
        "assistant_history" => t!("plugins.permission.assistant_history"),
        "assistant_stream" => t!("plugins.permission.assistant_stream"),
        "assistant_retry" => t!("plugins.permission.assistant_retry"),
        "assistant_model_params" => t!("plugins.permission.assistant_model_params"),
        "assistant_tool_results" => t!("plugins.permission.assistant_tool_results"),
        "assistant_policy" => t!("plugins.permission.assistant_policy"),
        "assistant_surface" => t!("plugins.permission.assistant_surface"),
        "workspace_read" => t!("plugins.permission.workspace_read"),
        "browser_attach" => t!("plugins.permission.browser_attach"),
        "browser_capture" => t!("plugins.permission.browser_capture"),
        "loopback" => t!("plugins.permission.loopback"),
        other => return SharedString::from(other.to_owned()),
    };
    label.into_owned().into()
}

pub fn assistant_contribution_permission_text(kind: app::AssistantContribution) -> SharedString {
    match kind {
        app::AssistantContribution::Skills => t!("plugins.permission.assistant_skills")
            .into_owned()
            .into(),
        app::AssistantContribution::Teams => t!("plugins.permission.assistant_teams")
            .into_owned()
            .into(),
        app::AssistantContribution::Sections => permission_text("assistant_prompt"),
        app::AssistantContribution::ReplaceAll => permission_text("assistant_prompt_replace"),
        app::AssistantContribution::Tools => permission_text("assistant_tools"),
        app::AssistantContribution::Commands => permission_text("assistant_commands"),
        app::AssistantContribution::BeforeTurn => permission_text("assistant_input"),
        app::AssistantContribution::AfterAssistant => permission_text("assistant_observe"),
        app::AssistantContribution::Request => permission_text("assistant_step"),
        app::AssistantContribution::StreamGate => permission_text("assistant_stream"),
        app::AssistantContribution::ToolResults => permission_text("assistant_tool_results"),
        app::AssistantContribution::Surfaces => permission_text("assistant_surface"),
    }
}

fn permission_reads_conversation(permission: &str) -> bool {
    matches!(
        permission,
        "assistant_input"
            | "assistant_observe"
            | "assistant_history"
            | "assistant_stream"
            | "assistant_tool_results"
            | "assistant_step"
            | "assistant_request_view"
    )
}

fn permission_uses_runtime_hooks(permission: &str) -> bool {
    matches!(
        permission,
        "assistant_step" | "assistant_stream" | "assistant_retry" | "assistant_tool_results"
    )
}

fn permission_style_row(id: ElementId, label: SharedString, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let check = Icon::new(concept(Concept::Copied))
        .with_size(Size::Small)
        .flex_shrink_0()
        .text_color(theme.colors.text.secondary);
    let text = typography(
        div().w_full().min_w_0().whitespace_normal(),
        TypographyRole::Body,
        size,
        cx,
    )
    .text_color(theme.colors.text.primary)
    .child(label);
    h_flex()
        .id(id)
        .test_support()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(theme.style.space.control_gap)
        .child(check)
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

pub fn show_plugin_contribution_confirmation(
    plugin_name: SharedString,
    kinds: Vec<app::AssistantContribution>,
    on_answer: Rc<dyn Fn(bool, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    let answered = Rc::new(Cell::new(false));
    window.open_app_dialog(cx, move |_, cx| {
        let theme = cx.global::<AppTheme>();
        let row_gap = theme.style.space.control_gap;
        let rows = kinds.iter().copied().map(|kind| {
            permission_style_row(
                ElementId::Name(
                    format!("plugin-contribution-kind-{}", kind.as_str()).into(),
                ),
                assistant_contribution_permission_text(kind),
                cx,
            )
        });
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap(row_gap)
            .children(rows);
        let title_name = plugin_name.to_string();
        let confirm_answered = answered.clone();
        let confirm_answer = on_answer.clone();
        let close_answered = answered.clone();
        let close_answer = on_answer.clone();
        AppDialog::new("plugin-contribution-confirm")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .title(t!("plugins.assistant.confirm.title", name = title_name))
            .subtitle(t!("plugins.assistant.confirm.body"))
            .child(body)
            .actions(
                DialogActions::new()
                    .cancel(t!("plugins.assistant.confirm.deny"))
                    .primary(t!("plugins.assistant.confirm.allow")),
            )
            .on_confirm(move |_, window, cx| {
                if !confirm_answered.replace(true) {
                    (confirm_answer)(true, window, cx);
                }
                window.close_dialog(cx);
                false
            })
            .on_close(move |window, cx| {
                if !close_answered.replace(true) {
                    (close_answer)(false, window, cx);
                }
            })
    });
}

fn policy_key_slug(key: app::PolicyKey) -> &'static str {
    match key {
        app::PolicyKey::ToolOutputBytes => "tool_output_bytes",
        app::PolicyKey::FileReadBytes => "file_read_bytes",
        app::PolicyKey::RequestContextChars => "request_context_chars",
    }
}

fn policy_key_label(key: app::PolicyKey) -> SharedString {
    let label = match key {
        app::PolicyKey::ToolOutputBytes => t!("plugins.policy_confirm.key.tool_output_bytes"),
        app::PolicyKey::FileReadBytes => t!("plugins.policy_confirm.key.file_read_bytes"),
        app::PolicyKey::RequestContextChars => {
            t!("plugins.policy_confirm.key.request_context_chars")
        }
    };
    label.into_owned().into()
}

fn policy_change_value(value: u64) -> String {
    crate::format::integer(i64::try_from(value).unwrap_or(i64::MAX))
}

fn policy_change_row(change: &app::PluginPolicyConfirmChange, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let text = t!(
        "plugins.policy_confirm.change_row",
        key = policy_key_label(change.key()),
        old = policy_change_value(change.old_value()),
        new = policy_change_value(change.new_value()),
        hard = policy_change_value(change.hard_limit()),
    );
    typography(
        div()
            .id(ElementId::Name(
                format!(
                    "plugin-policy-confirm-change-{}",
                    policy_key_slug(change.key())
                )
                .into(),
            ))
            .test_support()
            .w_full()
            .min_w_0()
            .whitespace_normal(),
        TypographyRole::Body,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.primary)
    .child(SharedString::from(text.into_owned()))
    .into_any_element()
}

fn answer_policy_confirmation(handle: &app::AppHandle, confirmation_id: &str, approved: bool) {
    if let Err(error) = handle.answer_plugin_policy_confirmation(confirmation_id, approved) {
        logging::debug!(
            error.code = %error.code(),
            "plugin policy confirmation expired"
        );
    }
}

pub fn show_plugin_policy_confirmation(
    window: &mut Window,
    cx: &mut App,
    handle: app::AppHandle,
    confirmation_id: String,
    plugin_name: String,
    changes: Vec<app::PluginPolicyConfirmChange>,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    let answered = Arc::new(AtomicBool::new(false));
    window.open_app_dialog(cx, move |_, cx| {
        let row_gap = cx.global::<AppTheme>().style.space.control_gap;
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap(row_gap)
            .children(changes.iter().map(|change| policy_change_row(change, cx)));
        let title_name = plugin_name.clone();
        let confirm_answered = answered.clone();
        let confirm_handle = handle.clone();
        let confirm_id = confirmation_id.clone();
        let close_answered = answered.clone();
        let close_handle = handle.clone();
        let close_id = confirmation_id.clone();
        AppDialog::new("plugin-policy-confirm")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .title(t!("plugins.policy_confirm.title"))
            .subtitle(t!(
                "plugins.policy_confirm.body",
                plugin_name = title_name
            ))
            .child(body)
            .actions(
                DialogActions::new()
                    .cancel(t!("plugins.policy_confirm.cancel"))
                    .primary(t!("plugins.policy_confirm.confirm")),
            )
            .on_confirm(move |_, window, cx| {
                if !confirm_answered.swap(true, Ordering::AcqRel) {
                    answer_policy_confirmation(&confirm_handle, &confirm_id, true);
                }
                window.close_dialog(cx);
                false
            })
            .on_close(move |_, _| {
                if !close_answered.swap(true, Ordering::AcqRel) {
                    answer_policy_confirmation(&close_handle, &close_id, false);
                }
            })
    });
}

fn plugin_status_element_id(status: &app::PluginNodeStatus) -> ElementId {
    ElementId::NamedChild(
        Arc::new(ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-status".into())),
            status.plugin().as_str().to_owned().into(),
        )),
        status.lease().as_str().to_owned().into(),
    )
}

pub fn plugin_status_row(
    status: &app::PluginNodeStatus,
    cancelling: bool,
    on_cancel: PluginDialogHandler,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let a11y = t!(
        "canvas.semantic.plugin_status.by",
        plugin = status.plugin_name(),
        label = status.label()
    );
    let cancel = IconButton::new(
        ElementId::NamedChild(Arc::new(plugin_status_element_id(status)), "cancel".into()),
        concept(Concept::Close),
        t!("canvas.semantic.plugin_status.cancel"),
    )
    .with_size(Size::Small)
    .disabled(cancelling)
    .on_click(move |_, window, cx| on_cancel(window, cx));
    h_flex()
        .id(plugin_status_element_id(status))
        .role(Role::Status)
        .aria_label(a11y)
        .w_full()
        .min_w_0()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(StatusDot::new(StatusTone::Running))
        .child(
            typography(
                div().flex_1().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(status.label().to_owned()),
        )
        .when(cancelling, |row| {
            row.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("canvas.semantic.plugin_status.cancelling")),
            )
        })
        .when(status.cancellable(), |row| row.child(cancel))
        .into_any_element()
}

pub fn plugin_node_actions_menu(
    actions: &[app::PluginNodeAction],
    on_select: PluginNodeActionHandler,
) -> Option<AppMenu> {
    if actions.is_empty() {
        return None;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for action in actions {
        *counts.entry(action.label()).or_default() += 1;
    }
    let mut menu = AppMenu::new();
    for action in actions.iter().take(MAX_PLUGIN_NODE_MENU_ACTIONS) {
        let label = if counts.get(action.label()).copied().unwrap_or_default() > 1 {
            SharedString::from(format!("{} ({})", action.label(), action.plugin().as_str()))
        } else {
            SharedString::from(action.label().to_owned())
        };
        let disabled = action.disabled();
        let action = action.clone();
        let on_select = on_select.clone();
        let item = AppMenuItem::new(label).disabled(disabled);
        let item = if disabled {
            item
        } else {
            item.on_select(move |_, window, cx| on_select(&action, window, cx))
        };
        menu = menu.item(item);
    }
    let hidden = actions.len().saturating_sub(MAX_PLUGIN_NODE_MENU_ACTIONS);
    if hidden > 0 {
        menu = menu.item(
            AppMenuItem::new(t!(
                "canvas.semantic.plugin_actions.overflow",
                count = hidden
            ))
            .disabled(true),
        );
    }
    Some(menu)
}

pub(crate) fn show_install_confirmation(
    pending: app::PluginInspection,
    source_name: String,
    app_state: Entity<AppState>,
    restore: FocusHandle,
    fallback: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    let state = Rc::new(RefCell::new(PluginDialogState::default()));
    let closed = Rc::new(Cell::new(false));
    let body_scroll = ScrollHandle::new();
    let dialog_state = state.clone();
    let dialog_closed = closed.clone();
    let dialog_pending = pending.clone();
    let dialog_source = source_name.clone();
    let dialog_app_state = app_state.clone();
    let dialog_fallback = fallback;
    let dialog_restore = restore.clone();
    restore.focus(window, cx);
    window.open_app_dialog(cx, move |_, cx| {
        let confirm_closed = dialog_closed.clone();
        let cancel_closed = dialog_closed.clone();
        let pending = &dialog_pending;
        let state = dialog_state.borrow();
        let scroll = body_scroll.clone();
        let actions = DialogActions::new()
            .cancel(t!("shell.action.cancel"))
            .primary(t!("plugins.permission.confirm"))
            .primary_disabled(state.submitting);
        let copy_digest = IconButton::new(
            "plugin-install-copy-digest",
            concept(Concept::Copy),
            t!("plugins.permission.copy_digest"),
        )
        .with_size(Size::Small)
        .on_click({
            let digest = pending.digest().to_hex();
            move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(digest.clone()));
            }
        });
        let digest_text = pending.digest().to_hex();
        let digest_display = digest_text.get(..16).unwrap_or(&digest_text);
        let control_gap = cx.global::<AppTheme>().style.space.control_gap;
        let metadata = v_flex()
            .w_full()
            .min_w_0()
            .gap(control_gap)
            .child(field_value(
                t!("plugins.permission.source").into(),
                SharedString::from(dialog_source.clone()),
                cx,
            ))
            .child(
                FieldRow::new()
                    .child(field_value(
                        t!("plugins.permission.id").into(),
                        SharedString::from(pending.plugin().as_str()),
                        cx,
                    ))
                    .child(field_value(
                        t!("plugins.permission.version").into(),
                        SharedString::from(pending.version().to_string()),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(control_gap)
                    .child(field_label(
                        t!("plugins.permission.digest").into(),
                        cx,
                    ))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(control_gap)
                            .child(
                                typography(
                                    div().flex_1().min_w_0().truncate(),
                                    TypographyRole::Code,
                                    cx.global::<AppTheme>().style.default_size,
                                    cx,
                                )
                                .child(SharedString::from(digest_display.to_owned())),
                            )
                            .child(copy_digest),
                    ),
            );
        let mut body = v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .pr(Scrollbar::width())
            .gap(cx.global::<AppTheme>().style.space.section_gap)
            .child(metadata);
        if let Some(replaces) = pending.replaces() {
            body = body.child(
                InlineAlert::new(
                    "plugin-install-upgrade",
                    t!("plugins.permission.upgrade", version = replaces.to_string()),
                )
                .tone(StatusTone::Warning),
            );
        }
        if pending.digest_changed()
            && let Some(replaces) = pending.replaces()
        {
            body = body.child(
                InlineAlert::new(
                    "plugin-install-digest-changed",
                    t!(
                        "plugins.permission.digest_changed",
                        version = replaces.to_string()
                    ),
                )
                .tone(StatusTone::Warning),
            );
        }
        let permissions = pending.permissions();
        let network_origins: Vec<&str> = permissions
            .iter()
            .filter_map(|permission| permission.strip_prefix("network_origin:"))
            .collect();
        let reads_conversation = permissions
            .iter()
            .any(|permission| permission_reads_conversation(permission));
        if reads_conversation && !network_origins.is_empty() {
            let theme = cx.global::<AppTheme>();
            let size = theme.style.default_size;
            let mut notice = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(
                    InlineAlert::new(
                        "plugin-install-assistant-network",
                        t!("plugins.permission.assistant_network_notice"),
                    )
                    .tone(StatusTone::Warning),
                );
            for origin in network_origins {
                notice = notice.child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Code,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.primary)
                    .child(SharedString::from(origin.to_owned())),
                );
            }
            body = body.child(notice);
        }
        if permissions
            .iter()
            .any(|permission| permission_uses_runtime_hooks(permission))
        {
            body = body.child(
                InlineAlert::new(
                    "plugin-install-runtime-hooks",
                    t!("plugins.install.runtime_hooks_notice"),
                )
                .tone(StatusTone::Warning),
            );
        }
        let bundled_skills = pending.bundled_skills();
        let bundled_teams = pending.bundled_teams();
        if !bundled_skills.is_empty() || !bundled_teams.is_empty() {
            let theme = cx.global::<AppTheme>();
            let size = theme.style.default_size;
            let mut included = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap);
            for skill in bundled_skills {
                included = included.child(permission_style_row(
                    ElementId::Name(format!("plugin-install-skill-{skill}").into()),
                    t!("plugins.permission.bundled_skill", name = skill)
                        .into_owned()
                        .into(),
                    cx,
                ));
            }
            for team in bundled_teams {
                included = included.child(permission_style_row(
                    ElementId::Name(format!("plugin-install-team-{team}").into()),
                    t!("plugins.permission.bundled_team", name = team)
                        .into_owned()
                        .into(),
                    cx,
                ));
            }
            body = body
                .child(SectionHeader::new(t!("plugins.permission.included")))
                .child(included)
                .child(
                    typography(
                        div().min_w_0().whitespace_normal(),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(t!("plugins.permission.included_note")),
                );
        }
        let rows = permission_rows(permissions, cx);
        let permission_gap = cx.global::<AppTheme>().style.space.control_gap;
        body = body.child(SectionHeader::new(t!("plugins.permission.permissions")));
        if permissions.is_empty() {
            body = body.child(
                typography(
                    div().min_w_0().whitespace_normal(),
                    TypographyRole::Body,
                    cx.global::<AppTheme>().style.default_size,
                    cx,
                )
                .text_color(cx.global::<AppTheme>().colors.text.secondary)
                .child(t!("plugins.permission.none")),
            );
        } else {
            body = body.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(permission_gap)
                    .children(rows),
            );
            if permissions
                .iter()
                .any(|permission| permission_has_origin(permission))
            {
                body = body.child(
                    typography(
                        div().min_w_0().whitespace_normal(),
                        TypographyRole::Caption,
                        cx.global::<AppTheme>().style.default_size,
                        cx,
                    )
                    .text_color(cx.global::<AppTheme>().colors.text.muted)
                    .child(t!("plugins.permission.origin_note")),
                );
            }
        }
        if state.submitting {
            body = body.child(
                h_flex()
                    .items_center()
                    .gap(cx.global::<AppTheme>().style.space.control_gap)
                    .child(Spinner::new())
                    .child(SharedString::from(t!("settings.plugins.pending").into_owned())),
            );
        }
        if let Some(error) = state.error.clone() {
            body = body.child(error_alert("plugin-install-error", error));
        }
        body = body.child(
            Scrollbar::vertical(&scroll)
                .id("plugin-install-scrollbar")
                .mode(ScrollbarMode::Always),
        );
        let state = dialog_state.clone();
        let handle = dialog_app_state.read(cx).handle().clone();
        let ticket = pending.ticket().clone();
        let plugin_name = pending.name().to_owned();
        let confirm_restore = dialog_restore.clone();
        let cancel_restore = dialog_restore.clone();
        let confirm_fallback = dialog_fallback.clone();
        let cancel_fallback = dialog_fallback.clone();
        AppDialog::new("plugin-install")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .body_scroll(scroll)
            .title(t!(
                "plugins.permission.title",
                name = pending.name(),
                version = pending.version().to_string()
            ))
            .subtitle(t!("plugins.permission.body"))
            .child(body)
            .actions(actions)
            .on_confirm(move |_, window, cx| {
                if state.borrow().submitting {
                    return false;
                }
                state.borrow_mut().submitting = true;
                state.borrow_mut().error = None;
                window.refresh();
                let window_handle = window.window_handle();
                let request = app::PluginInstallRequest::new(ticket.clone()).approve_permissions();
                let handle = handle.clone();
                let state = state.clone();
                let closed = confirm_closed.clone();
                let plugin_name = plugin_name.clone();
                let confirm_restore = confirm_restore.clone();
                let confirm_fallback = confirm_fallback.clone();
                cx.spawn(async move |cx| {
                    let result = handle
                        .confirm_plugin_install(request, app::CancellationToken::new())
                        .await;
                    cx.update(|cx| {
                        if let Err(error) = window_handle.update(cx, |_, window, cx| match result {
                            Ok(_) => {
                                if !closed.get() {
                                    window.close_dialog(cx);
                                    defer_focus_restore(
                                        confirm_restore.clone(),
                                        confirm_fallback.clone(),
                                        window,
                                        cx,
                                    );
                                }
                                Toast::success(t!(
                                    "plugins.notice.installed",
                                    name = plugin_name.clone()
                                ))
                                .push(window, cx);
                            }
                            Err(error) => {
                                let localized = localize_error(&error);
                                state.borrow_mut().submitting = false;
                                state.borrow_mut().error = Some(localized.clone());
                                if closed.get() {
                                    Toast::error(localized.message).push(window, cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        }) {
                            logging::warn!(reason = ?error, "plugin install dialog window unavailable");
                        }
                    });
                })
                .detach();
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_closed.set(true);
                defer_focus_restore(cancel_restore.clone(), cancel_fallback.clone(), window, cx);
            })
    });
}

fn field_label(label: SharedString, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    typography(
        div().flex_shrink_0(),
        TypographyRole::FieldLabel,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.primary)
    .child(label)
    .into_any_element()
}

fn field_value(label: SharedString, value: SharedString, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let value = typography(
        div().w_full().min_w_0().whitespace_normal(),
        TypographyRole::Body,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.primary)
    .child(value)
    .into_any_element();
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(theme.style.space.control_gap)
        .child(field_label(label, cx))
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

fn permission_has_origin(permission: &str) -> bool {
    [
        "network_origin:",
        "browser_control_origin:",
        "browser_external_origin:",
        "browser_signin_origin:",
    ]
    .iter()
    .any(|prefix| permission.starts_with(prefix))
}

fn defer_focus_restore(
    restore: FocusHandle,
    fallback: FocusHandle,
    window: &mut Window,
    _cx: &mut App,
) {
    window.on_next_frame(move |window, cx| {
        if restore.is_rendered(window) {
            restore.focus(window, cx);
        } else {
            fallback.focus(window, cx);
        }
    });
}

fn error_alert(id: &'static str, error: LocalizedError) -> AnyElement {
    let mut alert = InlineAlert::new(id, error.message).tone(StatusTone::Danger);
    if let Some(quote) = error.external_quote {
        alert = alert.detail(quote);
    }
    alert.into_any_element()
}

pub(crate) fn show_uninstall_confirmation(
    plugin: app::InstalledPlugin,
    app_state: Entity<AppState>,
    restore: FocusHandle,
    fallback: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    let state = Rc::new(RefCell::new(PluginDialogState::default()));
    let closed = Rc::new(Cell::new(false));
    let dialog_state = state.clone();
    let dialog_closed = closed.clone();
    let dialog_plugin = plugin.clone();
    let dialog_app_state = app_state.clone();
    let dialog_fallback = fallback;
    let dialog_restore = restore.clone();
    restore.focus(window, cx);
    window.open_app_dialog(cx, move |_, cx| {
        let confirm_closed = dialog_closed.clone();
        let cancel_closed = dialog_closed.clone();
        let plugin = &dialog_plugin;
        let state = dialog_state.borrow();
        let delete = action_button("plugin-uninstall-delete-data", !state.submitting, cx)
            .outline()
            .danger()
            .label(t!("plugins.uninstall.delete_data"))
            .on_click({
                let plugin = dialog_plugin.clone();
                let app_state = dialog_app_state.clone();
                let restore = dialog_restore.clone();
                let fallback = dialog_fallback.clone();
                let closed = dialog_closed.clone();
                move |_, window, cx| {
                    let plugin = plugin.clone();
                    let app_state = app_state.clone();
                    let restore = restore.clone();
                    let fallback = fallback.clone();
                    closed.set(true);
                    window.close_dialog(cx);
                    window.defer(cx, move |window, cx| {
                        show_delete_data_confirmation(
                            plugin, app_state, restore, fallback, window, cx,
                        );
                    });
                }
            });
        let error_banner = state
            .error
            .clone()
            .map(|error| error_alert("plugin-uninstall-error", error));
        let state = dialog_state.clone();
        let handle = dialog_app_state.read(cx).handle().clone();
        let plugin_id = plugin.plugin().clone();
        let confirm_app_state = dialog_app_state.clone();
        let name = plugin.name().to_owned();
        let submitting = state.borrow().submitting;
        let confirm_restore = dialog_restore.clone();
        let cancel_restore = dialog_restore.clone();
        let confirm_fallback = dialog_fallback.clone();
        let cancel_fallback = dialog_fallback.clone();
        let identity = plugin_identity_line(plugin, cx);
        let mut dialog = AppDialog::new("plugin-uninstall")
            .variant(DialogVariant::Destructive)
            .size(DialogSize::Small)
            .title(t!("plugins.uninstall.title", name = name.clone()))
            .subtitle(t!("plugins.uninstall.body"))
            .child(identity);
        if let Some(banner) = error_banner {
            dialog = dialog.child(banner);
        }
        dialog
            .actions(
                DialogActions::new()
                    .leading(delete)
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("plugins.uninstall.confirm"))
                    .primary_disabled(submitting),
            )
            .on_confirm(move |_, window, cx| {
                if state.borrow().submitting {
                    return false;
                }
                let generation = match plugin_inventory_generation(
                    confirm_app_state.read(cx).handle(),
                    &plugin_id,
                ) {
                    Ok(generation) => generation,
                    Err(error) => {
                        state.borrow_mut().error = Some(localize_error(&error));
                        window.refresh();
                        return false;
                    }
                };
                state.borrow_mut().submitting = true;
                state.borrow_mut().error = None;
                window.refresh();
                let window_handle = window.window_handle();
                let request = app::PluginUninstallRequest::new(plugin_id.clone(), generation);
                let handle = handle.clone();
                let state = state.clone();
                let closed = confirm_closed.clone();
                let name = name.clone();
                let confirm_restore = confirm_restore.clone();
                let confirm_fallback = confirm_fallback.clone();
                cx.spawn(async move |cx| {
                    let result = handle.uninstall_plugin(request).await;
                    cx.update(|cx| {
                        if let Err(error) = window_handle.update(cx, |_, window, cx| match result {
                            Ok(_) => {
                                if !closed.get() {
                                    window.close_dialog(cx);
                                    defer_focus_restore(
                                        confirm_restore.clone(),
                                        confirm_fallback.clone(),
                                        window,
                                        cx,
                                    );
                                }
                                Toast::success(t!(
                                    "plugins.notice.uninstalled",
                                    name = name.clone()
                                ))
                                .push(window, cx);
                            }
                            Err(error) => {
                                let localized = localize_error(&error);
                                state.borrow_mut().submitting = false;
                                state.borrow_mut().error = Some(localized.clone());
                                if closed.get() {
                                    Toast::error(localized.message).push(window, cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        }) {
                            logging::warn!(reason = ?error, "plugin uninstall dialog window unavailable");
                        }
                    });
                })
                .detach();
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_closed.set(true);
                defer_focus_restore(cancel_restore.clone(), cancel_fallback.clone(), window, cx);
            })
    });
}

pub(crate) fn show_delete_data_confirmation(
    plugin: app::InstalledPlugin,
    app_state: Entity<AppState>,
    restore: FocusHandle,
    fallback: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    let state = Rc::new(RefCell::new(PluginDialogState::default()));
    let closed = Rc::new(Cell::new(false));
    let uninstalled = Rc::new(Cell::new(false));
    let dialog_state = state.clone();
    let dialog_closed = closed.clone();
    let dialog_uninstalled = uninstalled.clone();
    let dialog_app_state = app_state.clone();
    let dialog_fallback = fallback;
    let dialog_restore = restore.clone();
    restore.focus(window, cx);
    window.open_app_dialog(cx, move |_, cx| {
        let confirm_closed = dialog_closed.clone();
        let cancel_closed = dialog_closed.clone();
        let confirm_uninstalled = dialog_uninstalled.clone();
        let state = dialog_state.borrow();
        let error_banner = state
            .error
            .clone()
            .map(|error| error_alert("plugin-delete-data-error", error));
        let state = dialog_state.clone();
        let handle = dialog_app_state.read(cx).handle().clone();
        let plugin_id = plugin.plugin().clone();
        let confirm_app_state = dialog_app_state.clone();
        let name = plugin.name().to_owned();
        let submitting = state.borrow().submitting;
        let confirm_restore = dialog_restore.clone();
        let cancel_restore = dialog_restore.clone();
        let confirm_fallback = dialog_fallback.clone();
        let cancel_fallback = dialog_fallback.clone();
        let identity = plugin_identity_line(&plugin, cx);
        let mut dialog = AppDialog::new("plugin-delete-data")
            .variant(DialogVariant::Destructive)
            .size(DialogSize::Medium)
            .title(t!("plugins.delete_data.title", name = name.clone()))
            .subtitle(t!("plugins.delete_data.body"))
            .child(identity);
        if let Some(banner) = error_banner {
            dialog = dialog.child(banner);
        }
        dialog
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("plugins.delete_data.confirm"))
                    .primary_disabled(submitting),
            )
            .on_confirm(move |_, window, cx| {
                if state.borrow().submitting {
                    return false;
                }
                let request = if confirm_uninstalled.get() {
                    None
                } else {
                    match plugin_inventory_generation(
                        confirm_app_state.read(cx).handle(),
                        &plugin_id,
                    ) {
                        Ok(generation) => Some(app::PluginUninstallRequest::new(
                            plugin_id.clone(),
                            generation,
                        )),
                        Err(error) => {
                            state.borrow_mut().error = Some(localize_error(&error));
                            window.refresh();
                            return false;
                        }
                    }
                };
                state.borrow_mut().submitting = true;
                state.borrow_mut().error = None;
                window.refresh();
                let window_handle = window.window_handle();
                let handle = handle.clone();
                let state = state.clone();
                let closed = confirm_closed.clone();
                let uninstalled = confirm_uninstalled.clone();
                let plugin_id = plugin_id.clone();
                let name = name.clone();
                let confirm_restore = confirm_restore.clone();
                let confirm_fallback = confirm_fallback.clone();
                cx.spawn(async move |cx| {
                    let result = async move {
                        if let Some(request) = request {
                            handle.uninstall_plugin(request).await?;
                            uninstalled.set(true);
                        }
                        let target = handle.plugin_deletion_target(&plugin_id).await?;
                        let approval = target.confirmed_by_user();
                        handle.delete_plugin_data(approval).await
                    }
                    .await;
                    cx.update(|cx| {
                        if let Err(error) = window_handle.update(cx, |_, window, cx| match result {
                            Ok(()) => {
                                if !closed.get() {
                                    window.close_dialog(cx);
                                    defer_focus_restore(
                                        confirm_restore.clone(),
                                        confirm_fallback.clone(),
                                        window,
                                        cx,
                                    );
                                }
                                Toast::success(t!(
                                    "plugins.notice.data_deleted",
                                    name = name.clone()
                                ))
                                .push(window, cx);
                            }
                            Err(error) => {
                                let localized = localize_error(&error);
                                state.borrow_mut().submitting = false;
                                state.borrow_mut().error = Some(localized.clone());
                                if closed.get() {
                                    Toast::error(localized.message).push(window, cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        }) {
                            logging::warn!(reason = ?error, "plugin delete data dialog window unavailable");
                        }
                    });
                })
                .detach();
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_closed.set(true);
                defer_focus_restore(cancel_restore.clone(), cancel_fallback.clone(), window, cx);
            })
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "the confirmation dialog mirrors the node action inputs"
)]
pub(crate) fn show_plugin_action_confirmation(
    action_label: SharedString,
    plugin_name: SharedString,
    node_title: SharedString,
    destinations: Vec<String>,
    restore: FocusHandle,
    window: &mut Window,
    cx: &mut App,
    on_confirm: PluginDialogHandler,
) {
    if MediaViewer::modal_active(window, cx) {
        return;
    }
    restore.focus(window, cx);
    let dialog_restore = restore.clone();
    window.open_app_dialog(cx, move |_, cx| {
        let theme = cx.global::<AppTheme>();
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!("plugins.action.plugin")).child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Body,
                        theme.style.default_size,
                        cx,
                    )
                    .child(plugin_name.clone()),
                ),
            )
            .child(
                Field::new(t!("plugins.action.node")).child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Body,
                        theme.style.default_size,
                        cx,
                    )
                    .child(node_title.clone()),
                ),
            );
        if !destinations.is_empty() {
            let mut destination_list = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap);
            for destination in &destinations {
                destination_list = destination_list.child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Code,
                        theme.style.default_size,
                        cx,
                    )
                    .child(SharedString::from(destination.clone())),
                );
            }
            body = body
                .child(
                    Field::new(t!("plugins.action.destinations")).child(destination_list),
                )
                .child(
                    typography(
                        div().min_w_0().whitespace_normal(),
                        TypographyRole::Caption,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(t!("plugins.permission.origin_note")),
                );
        }
        let on_confirm = on_confirm.clone();
        let confirm_restore = dialog_restore.clone();
        let cancel_restore = dialog_restore.clone();
        AppDialog::new("plugin-action-confirm")
            .variant(DialogVariant::Confirm)
            .size(DialogSize::Medium)
            .title(t!("plugins.action.title", action = action_label.clone()))
            .subtitle(t!("plugins.action.body", plugin = plugin_name.clone()))
            .child(body)
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("plugins.action.confirm")),
            )
            .on_confirm(move |_, window, cx| {
                on_confirm(window, cx);
                let restore = confirm_restore.clone();
                window.defer(cx, move |window, cx| restore.focus(window, cx));
                true
            })
            .on_cancel(move |_, window, cx| {
                let restore = cancel_restore.clone();
                window.defer(cx, move |window, cx| restore.focus(window, cx));
            })
    });
}

pub fn plugin_capture_confirmation_bar(
    capture: &app::PluginCaptureConfirmation,
    plugin_name: &str,
    node_title: &str,
    busy: bool,
    on_confirm: PluginDialogHandler,
    on_dismiss: PluginDialogHandler,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let formatted_size = crate::format::size(capture.size_bytes());
    let (title, body) = match (capture.ambiguous(), capture.overwrite_existing()) {
        (true, true) => (
            t!("plugins.capture.title_both", node = node_title),
            t!(
                "plugins.capture.body_both",
                plugin = plugin_name,
                size = formatted_size.as_str()
            ),
        ),
        (true, false) => (
            t!("plugins.capture.title_ambiguous", node = node_title),
            t!(
                "plugins.capture.body_ambiguous",
                plugin = plugin_name,
                size = formatted_size.as_str()
            ),
        ),
        (false, true) | (false, false) => (
            t!("plugins.capture.title_overwrite", node = node_title),
            t!(
                "plugins.capture.body_overwrite",
                plugin = plugin_name,
                size = formatted_size.as_str()
            ),
        ),
    };
    let bar_id = ElementId::Name(SharedString::from(format!(
        "plugin-capture-{}",
        capture.id()
    )));
    let confirm_id = ElementId::NamedChild(Arc::new(bar_id.clone()), "confirm".into());
    let dismiss_id = ElementId::NamedChild(Arc::new(bar_id.clone()), "dismiss".into());
    let confirm = action_button(confirm_id, !busy, cx)
        .primary()
        .small()
        .label(t!("plugins.capture.confirm"))
        .on_click(move |_, window, cx| on_confirm(window, cx));
    let dismiss = action_button(dismiss_id, !busy, cx)
        .small()
        .label(t!("plugins.capture.dismiss"))
        .on_click(move |_, window, cx| on_dismiss(window, cx));
    h_flex()
        .id(bar_id)
        .role(Role::Alert)
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap(theme.style.space.panel_padding)
        .px(theme.style.space.panel_padding)
        .py(theme.style.space.control_gap)
        .border_b(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
        .bg(theme.colors.surface.panel)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(StatusDot::new(StatusTone::Warning))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div().min_w_0().truncate(), TypographyRole::Body, size, cx)
                                .text_color(theme.colors.text.primary)
                                .child(title),
                        )
                        .child(
                            typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(body),
                        ),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(dismiss)
                .child(confirm),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use gpui_kit::component::Root;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::dialog::Cancel;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        assistant_contribution_permission_text, permission_has_origin,
        permission_reads_conversation, permission_text, permission_uses_runtime_hooks,
        policy_change_value, policy_key_label, show_delete_data_confirmation,
        show_plugin_policy_confirmation, show_uninstall_confirmation,
    };
    use crate::i18n::{LocalePreference, scope_locale};
    use crate::state::AppState;

    #[test]
    fn permission_scopes_stay_exact_and_untrusted_origins_are_not_format_strings() {
        let _locale = scope_locale(LocalePreference::En, None);
        for (permission, origin) in [
            (
                "network_origin:https://api.example.com",
                "https://api.example.com",
            ),
            (
                "browser_control_origin:https://studio.example.com",
                "https://studio.example.com",
            ),
            (
                "browser_external_origin:https://docs.example.com",
                "https://docs.example.com",
            ),
            (
                "browser_signin_origin:https://login.example.com",
                "https://login.example.com",
            ),
        ] {
            assert!(permission_has_origin(permission));
            let label = permission_text(permission);
            assert_eq!(label.matches(origin).count(), 1);
            assert!(!label.contains("%{"));
        }
        assert!(!permission_has_origin("custom_scope:value"));
        assert_eq!(
            permission_text("custom_scope:value").to_string(),
            "custom_scope:value"
        );
        let origin = "https://api.example.com/%{origin}";
        let label = permission_text(&format!("network_origin:{origin}"));
        assert_eq!(label.matches(origin).count(), 1);
    }

    #[test]
    fn node_write_and_storage_permission_labels_match_the_published_copy() {
        {
            let _locale = scope_locale(LocalePreference::En, None);
            assert_eq!(
                permission_text("node_write").to_string(),
                "Can modify node prompts (undoable)"
            );
            assert_eq!(
                permission_text("storage").to_string(),
                "Store plugin data on this computer (up to 16 MiB)"
            );
        }
        {
            let _locale = scope_locale(LocalePreference::ZhCn, None);
            assert_eq!(
                permission_text("node_write").to_string(),
                "可修改节点提示词（可撤销）"
            );
            assert_eq!(
                permission_text("storage").to_string(),
                "可在本机保存插件数据（最多 16 MiB）"
            );
        }
    }

    #[test]
    fn v15_permission_labels_match_the_published_copy() {
        let cases = [
            (
                "assistant_step",
                "Can add content before each model request",
                "可在此次对话的每次模型请求前追加内容",
            ),
            (
                "assistant_request_view",
                "Can rewrite the request view sent to the model for a single request (remove, rewrite, or insert messages, remove tools) without changing saved history",
                "可改写仅本次发送给模型的请求视图（移除、改写或插入消息，移除工具），不会写入会话历史",
            ),
            (
                "assistant_history",
                "Can read this conversation's message history",
                "可读取当前会话的消息历史",
            ),
            (
                "assistant_stream",
                "Can inspect and intercept assistant replies and visible thinking before display",
                "可在展示前检查并拦截助手的回复和思考内容",
            ),
            (
                "assistant_retry",
                "Can retry model requests automatically in the same turn (may increase usage)",
                "可在同一回合内自动重试模型请求（可能增加用量）",
            ),
            (
                "assistant_model_params",
                "Can adjust model request parameters",
                "可调整模型请求参数",
            ),
            (
                "assistant_tool_results",
                "Can read and rewrite tool results",
                "可读取并改写工具返回结果",
            ),
            (
                "assistant_policy",
                "Can request runtime limit changes (you must confirm)",
                "可请求调整运行上限（需要你确认）",
            ),
            (
                "assistant_surface",
                "Can add assistant panels and actions",
                "可在助手界面添加面板和操作",
            ),
            (
                "workspace_read",
                "Can read text files in this project (may include project secrets/credentials; excludes .openflow/.agent/.git and default sensitive files)",
                "可读取当前项目的文本文件（可能包含项目内密钥/凭据文件；.openflow/.agent/.git 与默认敏感文件除外）",
            ),
        ];
        {
            let _locale = scope_locale(LocalePreference::En, None);
            for (permission, english, _) in cases {
                assert_eq!(permission_text(permission).to_string(), english);
            }
        }
        {
            let _locale = scope_locale(LocalePreference::ZhCn, None);
            for (permission, _, chinese) in cases {
                assert_eq!(permission_text(permission).to_string(), chinese);
            }
        }
    }

    #[test]
    fn v15_permissions_drive_install_notices() {
        for permission in [
            "assistant_input",
            "assistant_observe",
            "assistant_history",
            "assistant_stream",
            "assistant_tool_results",
            "assistant_step",
            "assistant_request_view",
        ] {
            assert!(permission_reads_conversation(permission));
        }
        assert!(!permission_reads_conversation("assistant_model_params"));
        for permission in [
            "assistant_step",
            "assistant_stream",
            "assistant_retry",
            "assistant_tool_results",
        ] {
            assert!(permission_uses_runtime_hooks(permission));
        }
        assert!(!permission_uses_runtime_hooks("assistant_history"));
    }

    #[test]
    fn v15_assistant_contributions_use_their_permission_labels() {
        let _locale = scope_locale(LocalePreference::En, None);
        for (kind, permission) in [
            (app::AssistantContribution::Request, "assistant_step"),
            (app::AssistantContribution::StreamGate, "assistant_stream"),
            (
                app::AssistantContribution::ToolResults,
                "assistant_tool_results",
            ),
            (app::AssistantContribution::Surfaces, "assistant_surface"),
        ] {
            assert_eq!(
                assistant_contribution_permission_text(kind),
                permission_text(permission)
            );
        }
    }

    fn install_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn start_app() -> (tokio::runtime::Runtime, TestAppHarness) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        (runtime, harness)
    }

    fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
        for _ in 0..rounds {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
    }

    fn install_differing_generation_fixture(
        runtime: &tokio::runtime::Runtime,
        harness: &TestAppHarness,
    ) -> app::InstalledPlugin {
        runtime
            .block_on(harness.install_plugin_fixture("example.preferences"))
            .expect("installed fixture");
        let inventory = harness
            .handle()
            .plugin_inventory()
            .expect("plugin inventory");
        let plugin = inventory
            .plugins()
            .first()
            .cloned()
            .expect("installed plugin");
        assert_ne!(inventory.generation(), plugin.generation());
        plugin
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn wait_for_dialog_primary(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        dialog: &str,
    ) -> bool {
        for _ in 0..100 {
            let visible = window.update(|window, cx| {
                window.render_frame(cx);
                window.has_active_dialog(cx)
                    && window.try_find(format!("{dialog}-primary")).is_some()
            });
            if visible {
                return true;
            }
            pump(runtime, window, 1);
        }
        false
    }

    fn wait_for_dialog_result(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        error_id: &str,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            let (closed, error_visible) = window.update(|window, cx| {
                window.render_frame(cx);
                (
                    !window.has_active_dialog(cx),
                    window.try_find(error_id.to_owned()).is_some(),
                )
            });
            assert!(!error_visible, "dialog reported an error");
            if closed {
                return;
            }
            assert!(Instant::now() < deadline, "dialog did not complete");
        }
    }

    #[gpui_kit::test]
    fn uninstall_request_uses_the_inventory_generation(cx: &mut TestAppContext) {
        install_theme(cx);
        let (runtime, harness) = start_app();
        let plugin = install_differing_generation_fixture(&runtime, &harness);
        let handle = harness.handle();
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let mut window = window.clone();
        {
            let handle = handle.clone();
            let plugin = plugin.clone();
            window.update(|window, cx| {
                let app_state = cx.new(|cx| AppState::new(handle, cx));
                let restore = cx.focus_handle();
                let fallback = cx.focus_handle();
                show_uninstall_confirmation(plugin, app_state, restore, fallback, window, cx);
            });
        }
        assert!(wait_for_dialog_primary(
            &runtime,
            &mut window,
            "plugin-uninstall"
        ));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("plugin-uninstall-primary", cx);
        });
        wait_for_dialog_result(&runtime, &mut window, "plugin-uninstall-error");
        assert!(
            handle
                .plugin_inventory()
                .expect("plugin inventory")
                .plugins()
                .is_empty()
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn delete_data_request_uses_the_inventory_generation(cx: &mut TestAppContext) {
        install_theme(cx);
        let (runtime, harness) = start_app();
        let plugin = install_differing_generation_fixture(&runtime, &harness);
        let handle = harness.handle();
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let mut window = window.clone();
        {
            let handle = handle.clone();
            let plugin = plugin.clone();
            window.update(|window, cx| {
                let app_state = cx.new(|cx| AppState::new(handle, cx));
                let restore = cx.focus_handle();
                let fallback = cx.focus_handle();
                show_delete_data_confirmation(plugin, app_state, restore, fallback, window, cx);
            });
        }
        assert!(wait_for_dialog_primary(
            &runtime,
            &mut window,
            "plugin-delete-data"
        ));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("plugin-delete-data-primary", cx);
        });
        wait_for_dialog_result(&runtime, &mut window, "plugin-delete-data-error");
        assert!(
            handle
                .plugin_inventory()
                .expect("plugin inventory")
                .plugins()
                .is_empty()
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn policy_confirmation_copy_uses_published_labels_and_number_format() {
        {
            let _locale = scope_locale(LocalePreference::En, None);
            assert_eq!(
                policy_key_label(app::PolicyKey::ToolOutputBytes).to_string(),
                "Tool output size limit"
            );
            assert_eq!(
                policy_key_label(app::PolicyKey::FileReadBytes).to_string(),
                "Project file read size limit"
            );
            assert_eq!(
                policy_key_label(app::PolicyKey::RequestContextChars).to_string(),
                "Per-request plugin context limit"
            );
            let row = rust_i18n::t!(
                "plugins.policy_confirm.change_row",
                key = policy_key_label(app::PolicyKey::ToolOutputBytes),
                old = policy_change_value(65_536),
                new = policy_change_value(131_072),
                hard = policy_change_value(524_288),
            );
            assert_eq!(
                row.to_string(),
                "Tool output size limit: 65,536 -> 131,072 (max 524,288)"
            );
        }
        {
            let _locale = scope_locale(LocalePreference::ZhCn, None);
            assert_eq!(
                policy_key_label(app::PolicyKey::ToolOutputBytes).to_string(),
                "工具输出字节上限"
            );
            assert_eq!(
                policy_key_label(app::PolicyKey::FileReadBytes).to_string(),
                "项目文件读取字节上限"
            );
            assert_eq!(
                policy_key_label(app::PolicyKey::RequestContextChars).to_string(),
                "单请求插件上下文上限"
            );
            let row = rust_i18n::t!(
                "plugins.policy_confirm.change_row",
                key = policy_key_label(app::PolicyKey::RequestContextChars),
                old = policy_change_value(8_192),
                new = policy_change_value(16_384),
                hard = policy_change_value(32_768),
            );
            assert_eq!(
                row.to_string(),
                "单请求插件上下文上限：8,192 -> 16,384（硬上限 32,768）"
            );
        }
    }

    #[gpui_kit::test]
    fn policy_confirmation_lists_changes_and_answers_on_confirm_and_cancel(
        cx: &mut TestAppContext,
    ) {
        install_theme(cx);
        let _locale = scope_locale(LocalePreference::En, None);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let mut window = window.clone();
        let changes = vec![
            app::PluginPolicyConfirmChange {
                key: app::PolicyKey::ToolOutputBytes,
                old_value: 65_536,
                new_value: 131_072,
                hard_limit: 524_288,
            },
            app::PluginPolicyConfirmChange {
                key: app::PolicyKey::RequestContextChars,
                old_value: 8_192,
                new_value: 16_384,
                hard_limit: 32_768,
            },
        ];
        window.update(|window, cx| {
            show_plugin_policy_confirmation(
                window,
                cx,
                handle.clone(),
                "missing-confirmation".to_owned(),
                "Prompt Kit".to_owned(),
                changes.clone(),
            );
        });
        assert!(wait_for_dialog_primary(
            &runtime,
            &mut window,
            "plugin-policy-confirm"
        ));
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window
                .try_find("plugin-policy-confirm-change-tool_output_bytes")
                .is_some());
            assert!(window
                .try_find("plugin-policy-confirm-change-request_context_chars")
                .is_some());
            window.click("plugin-policy-confirm-primary", cx);
        });
        wait_for_dialog_result(&runtime, &mut window, "plugin-policy-confirm-error");
        window.update(|window, cx| {
            show_plugin_policy_confirmation(
                window,
                cx,
                handle.clone(),
                "missing-confirmation".to_owned(),
                "Prompt Kit".to_owned(),
                changes,
            );
        });
        assert!(wait_for_dialog_primary(
            &runtime,
            &mut window,
            "plugin-policy-confirm"
        ));
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("plugin-policy-confirm-cancel").is_some());
            window.dispatch_action(Box::new(Cancel), cx);
        });
        wait_for_dialog_result(&runtime, &mut window, "plugin-policy-confirm-error");
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
