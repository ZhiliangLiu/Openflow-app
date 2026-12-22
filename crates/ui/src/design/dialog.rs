use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::{ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, Cancel, Confirm, Dialog, DialogEntrance};
use gpui_kit::component::{Icon, Sizable as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Div, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement, Pixels, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use super::ActionButton;
use super::row::styled_text;
use super::scroll_region::{contain_vertical_scroll, persistent_scroll_handle};
use super::surface::inner_radius;

type DialogConfirm = dyn Fn(&ClickEvent, &mut Window, &mut App) -> bool;
type DialogCancel = dyn Fn(&ClickEvent, &mut Window, &mut App);
type DialogClosed = dyn Fn(&mut Window, &mut App);

#[derive(Clone)]
struct DialogCloseState {
    closed: Rc<Cell<bool>>,
    handler: Rc<RefCell<Option<Rc<DialogClosed>>>>,
}

impl DialogCloseState {
    fn new() -> Self {
        Self {
            closed: Rc::new(Cell::new(false)),
            handler: Rc::new(RefCell::new(None)),
        }
    }

    fn fire(&self, window: &mut Window, cx: &mut App) {
        if self.closed.replace(true) {
            return;
        }
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler {
            (handler.as_ref())(window, cx);
        }
    }
}

struct DialogCloseWatcher {
    _release: Subscription,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogVariant {
    #[default]
    Form,
    Confirm,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogSize {
    Small,
    #[default]
    Medium,
    Large,
    Preview,
}

#[derive(Default)]
pub struct DialogActions {
    cancel: Option<SharedString>,
    primary: Option<SharedString>,
    leading: Option<ActionButton>,
    primary_disabled: bool,
    primary_disabled_reason: Option<SharedString>,
}

impl DialogActions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self
    }

    pub fn primary(mut self, label: impl Into<SharedString>) -> Self {
        self.primary = Some(label.into());
        self
    }

    pub fn leading(mut self, button: ActionButton) -> Self {
        self.leading = Some(button);
        self
    }

    pub fn primary_disabled(mut self, disabled: bool) -> Self {
        self.primary_disabled = disabled;
        self
    }

    pub fn primary_disabled_reason(mut self, reason: Option<SharedString>) -> Self {
        self.primary_disabled_reason = reason;
        self
    }

    fn primary_enabled(&self) -> bool {
        self.primary.is_some() && !self.primary_disabled
    }

    fn cancel_label(&self) -> SharedString {
        self.cancel
            .clone()
            .unwrap_or_else(|| SharedString::from(t!("shell.action.cancel").into_owned()))
    }

    fn element(
        self,
        id: &ElementId,
        destructive: bool,
        alert: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let theme = cx.global::<AppTheme>().clone();
        let dialog = &theme.style.dialog;
        let primary_disabled = self.primary_disabled;
        let cancel_anchor = window
            .use_keyed_state((id.clone(), "cancel-anchor"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let cancel = super::action_button(format!("{id}-cancel"), true, cx)
            .label(self.cancel_label())
            .child(div().absolute().size_0().track_focus(&cancel_anchor))
            .on_click(move |_, window, cx| {
                cancel_anchor.dispatch_action(&Cancel, window, cx);
            });
        let disabled_reason = self
            .primary_disabled_reason
            .filter(|_| primary_disabled && self.primary.is_some());
        let primary = self.primary.map(|label| {
            let primary_anchor = window
                .use_keyed_state((id.clone(), "primary-anchor"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone();
            let button = super::action_button(format!("{id}-primary"), !primary_disabled, cx)
                .label(label.clone())
                .child(div().absolute().size_0().track_focus(&primary_anchor))
                .on_click(move |_, window, cx| {
                    primary_anchor.dispatch_action(&Confirm { secondary: false }, window, cx);
                });
            let button = if destructive {
                button.danger()
            } else {
                button.primary()
            };
            let Some(reason) = disabled_reason.clone() else {
                return button.into_any_element();
            };
            let ring = theme.focus_ring(
                theme::FocusRingPlacement::Outset,
                theme.colors.surface.sunken,
            );
            h_flex()
                .id((id.clone(), "primary-wrap"))
                .flex_none()
                .focusable()
                .tab_stop(true)
                .aria_label(label)
                .aria_description(reason.clone())
                .focus_visible(move |style| style.shadow(ring))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(reason.clone()).build(window, cx)
                })
                .child(button)
                .into_any_element()
        });
        let leading = self.leading.map(|button| {
            if destructive {
                button.outline().danger()
            } else {
                button
            }
        });
        let mut footer = h_flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(dialog.action_gap)
            .when(leading.is_some(), |footer| footer.justify_between())
            .when(leading.is_none(), |footer| footer.justify_end());
        if !alert {
            footer = footer
                .px(dialog.footer_padding_x)
                .py(dialog.footer_padding_y)
                .mx(-dialog.header_padding_x)
                .bg(theme.colors.surface.sunken)
                .border_t(theme.style.border.width)
                .border_color(theme.colors.border.subtle)
                .rounded_b(inner_radius(
                    theme.style.radius.overlay,
                    theme.style.border.width,
                ));
        }
        footer
            .when_some(disabled_reason, |footer, reason| {
                footer.child(
                    styled_text(
                        div()
                            .id((id.clone(), "disabled-reason"))
                            .test_support()
                            .when(leading.is_none(), |reason_box| reason_box.flex_1())
                            .when(leading.is_some(), |reason_box| reason_box.w_full())
                            .min_w_0()
                            .whitespace_normal(),
                        TypographyRole::Caption,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(reason),
                )
            })
            .when_some(leading, |footer, leading| footer.child(leading))
            .child(
                h_flex()
                    .gap(dialog.action_gap)
                    .flex_wrap()
                    .map(|actions| {
                        if destructive {
                            actions.child(cancel).children(primary)
                        } else {
                            actions.flex_row_reverse().children(primary).child(cancel)
                        }
                    }),
            )
    }
}

pub struct AppDialog {
    id: ElementId,
    variant: DialogVariant,
    size: DialogSize,
    width: Option<Pixels>,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    actions: DialogActions,
    dirty: bool,
    hint: Option<SharedString>,
    max_height: Option<Pixels>,
    body_scroll: Option<ScrollHandle>,
    children: Vec<AnyElement>,
    on_confirm: Option<Rc<DialogConfirm>>,
    on_cancel: Option<Rc<DialogCancel>>,
    on_close: Option<Rc<DialogClosed>>,
    close_state: Option<DialogCloseState>,
}

impl AppDialog {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            variant: DialogVariant::Form,
            size: DialogSize::Medium,
            width: None,
            title: None,
            subtitle: None,
            actions: DialogActions::new(),
            dirty: false,
            hint: None,
            max_height: None,
            body_scroll: None,
            children: Vec::new(),
            on_confirm: None,
            on_cancel: None,
            on_close: None,
            close_state: None,
        }
    }

    pub fn variant(mut self, variant: DialogVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: DialogSize) -> Self {
        self.size = size;
        self
    }

    pub fn body_scroll(mut self, handle: ScrollHandle) -> Self {
        self.body_scroll = Some(handle);
        self
    }

    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn actions(mut self, actions: DialogActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn max_h(mut self, max_height: impl Into<Pixels>) -> Self {
        self.max_height = Some(max_height.into());
        self
    }

    pub fn on_confirm(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    fn build_form(
        self,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut App,
        discard_pending: Rc<Cell<bool>>,
    ) -> Dialog {
        let theme = cx.global::<AppTheme>().clone();
        let Self {
            id,
            variant: _,
            size,
            width,
            title,
            subtitle,
            actions,
            dirty,
            hint,
            max_height,
            body_scroll,
            children,
            on_confirm,
            on_cancel,
            on_close,
            close_state,
        } = self;
        if let Some(state) = &close_state {
            *state.handler.borrow_mut() = on_close.clone();
        }
        let primary_enabled = actions.primary_enabled();
        let footer = actions.element(&id, false, false, window, cx);
        let viewport = window.viewport_size();
        let has_body = subtitle.is_some() || hint.is_some() || !children.is_empty();
        let body = has_body.then(|| {
            let scroll = body_scroll.unwrap_or_else(|| {
                persistent_scroll_handle((id.clone(), "body-scroll"), window, cx)
            });
            v_flex()
                .id((id.clone(), "body"))
                .test_support()
                .mx(-theme.style.dialog.header_padding_x)
                .px(theme.style.dialog.body_padding)
                .max_h(dialog_body_max_height_within(
                    &theme,
                    viewport.height,
                    max_height,
                ))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .on_scroll({
                    let scroll = scroll.clone();
                    move |event, window, cx| contain_vertical_scroll(&scroll, event, window, cx)
                })
                .gap(theme.style.space.section_gap)
                .pt(theme.style.dialog.body_padding)
                .pb(theme.style.dialog.body_padding)
                .when_some(subtitle, |body, subtitle| {
                    body.child(
                        styled_text(div(), TypographyRole::Body, theme.style.default_size, cx)
                            .flex_shrink_0()
                            .text_color(theme.colors.text.secondary)
                            .child(subtitle),
                    )
                })
                .when_some(hint, |body, hint| {
                    body.child(
                        styled_text(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .id(ElementId::NamedChild(Arc::new(id.clone()), "hint".into()))
                            .test_support()
                            .flex_shrink_0()
                            .text_color(theme.colors.text.muted)
                            .child(hint),
                    )
                })
                .children(
                    children
                        .into_iter()
                        .map(|child| div().w_full().min_w_0().flex_shrink_0().child(child)),
                )
        });
        let dialog = dialog
            .width(clamp_dialog_width(&theme, size, width, viewport.width))
            .margin_top(dialog_top_margin(&theme, viewport.height))
            .entrance(DialogEntrance::FadeSlide)
            .overlay_closable(!dirty)
            .bg(theme.colors.surface.raised)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .rounded(theme.style.radius.overlay)
            .shadow(theme.floating_shadow(Elevation::Overlay))
            .px(theme.style.dialog.header_padding_x)
            .pt(theme.style.dialog.header_padding_y)
            .pb(Pixels::ZERO)
            .when_some(max_height, |dialog, max_height| dialog.max_h(max_height))
            .footer(footer)
            .when_some(title, |dialog, title| dialog.title(title))
            .when_some(body, |dialog, body| dialog.child(body));
        let clean_cancel = on_cancel.clone();
        let pending = discard_pending.clone();
        let discard_on_close = on_close.clone();
        let discard_close_state = close_state.clone();
        let window_close_state = close_state;
        dialog
            .on_ok(move |event, window, cx| {
                if !primary_enabled {
                    return false;
                }
                match &on_confirm {
                    Some(handler) => (handler.as_ref())(event, window, cx),
                    None => true,
                }
            })
            .on_cancel(
                move |event, window, cx| match cancel_outcome(dirty, pending.get()) {
                    CancelOutcome::Close => {
                        if let Some(handler) = &clean_cancel {
                            (handler.as_ref())(event, window, cx);
                        }
                        true
                    }
                    CancelOutcome::VetoToDiscard => {
                        pending.set(true);
                        let cancel = clean_cancel.clone();
                        let pending = pending.clone();
                        let on_close = discard_on_close.clone();
                        let close_state = discard_close_state.clone();
                        window.defer(cx, move |window, cx| {
                            open_discard_dialog(window, cx, pending, cancel, on_close, close_state);
                        });
                        false
                    }
                    CancelOutcome::VetoWhileDiscardPending => false,
                },
            )
            .on_close(move |_, window, cx| {
                if let Some(state) = &window_close_state {
                    state.fire(window, cx);
                } else if let Some(handler) = &on_close {
                    (handler.as_ref())(window, cx);
                }
            })
    }

    fn build_alert(self, alert: AlertDialog, window: &mut Window, cx: &mut App) -> AlertDialog {
        let theme = cx.global::<AppTheme>().clone();
        let Self {
            id,
            variant,
            size,
            width,
            title,
            subtitle,
            actions,
            dirty: _,
            hint: _,
            max_height,
            body_scroll: _,
            children,
            on_confirm,
            on_cancel,
            on_close,
            close_state,
        } = self;
        if let Some(state) = &close_state {
            *state.handler.borrow_mut() = on_close.clone();
        }
        let window_close_state = close_state;
        let destructive = variant == DialogVariant::Destructive;
        let primary_enabled = actions.primary_enabled();
        let footer = actions.element(&id, destructive, true, window, cx);
        let viewport = window.viewport_size();
        let icon = destructive.then(|| {
            let size = theme.style.size_metrics(Size::Medium).button_height;
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(size)
                .rounded(theme.style.radius.full)
                .bg(theme.danger_surface())
                .child(
                    Icon::new(super::icons::status(super::StatusTone::Danger))
                        .with_size(Size::Medium)
                        .text_color(theme.colors.status.danger),
                )
        });
        alert
            .width(clamp_dialog_width(&theme, size, width, viewport.width))
            .margin_top(dialog_top_margin(&theme, viewport.height))
            .entrance(DialogEntrance::FadeSlide)
            .bg(theme.colors.surface.raised)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .rounded(theme.style.radius.overlay)
            .shadow(theme.floating_shadow(Elevation::Overlay))
            .p(theme.style.dialog.alert_padding)
            .gap(theme.style.dialog.alert_gap)
            .when_some(max_height, |alert, max_height| alert.max_h(max_height))
            .footer(footer)
            .when_some(title, |alert, title| alert.title(title))
            .when_some(subtitle, |alert, subtitle| alert.description(subtitle))
            .when_some(icon, |alert, icon| alert.icon(icon))
            .children(children)
            .on_ok(move |event, window, cx| {
                if !primary_enabled {
                    return false;
                }
                match &on_confirm {
                    Some(handler) => (handler.as_ref())(event, window, cx),
                    None => true,
                }
            })
            .on_cancel(move |event, window, cx| {
                if let Some(handler) = &on_cancel {
                    (handler.as_ref())(event, window, cx);
                }
                true
            })
            .on_close(move |_, window, cx| {
                if let Some(state) = &window_close_state {
                    state.fire(window, cx);
                } else if let Some(handler) = &on_close {
                    (handler.as_ref())(window, cx);
                }
            })
    }
}

impl ParentElement for AppDialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

pub trait AppDialogWindowExt {
    fn open_app_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(&mut Window, &mut App) -> AppDialog + 'static,
    );
}

impl AppDialogWindowExt for Window {
    fn open_app_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(&mut Window, &mut App) -> AppDialog + 'static,
    ) {
        self.prevent_default();
        let first = build(self, cx);
        let variant = first.variant;
        let id = first.id.clone();
        let close_state = first.on_close.as_ref().map(|_| DialogCloseState::new());
        if let (Some(state), Some(handler)) = (&close_state, &first.on_close) {
            *state.handler.borrow_mut() = Some(handler.clone());
        }
        let guard = close_state.as_ref().map(|state| {
            let state = state.clone();
            let window_handle = self.window_handle();
            cx.new(|cx| {
                let release = cx.on_release(move |_, cx| {
                    if let Err(error) =
                        window_handle.update(cx, |_, window, cx| state.fire(window, cx))
                    {
                        logging::debug!(reason = %error, "dialog close handler dropped");
                    }
                });
                DialogCloseWatcher { _release: release }
            })
        });
        let factory = Rc::new(build);
        let slot = Rc::new(RefCell::new(Some(first)));
        let discard = Rc::new(Cell::new(false));
        let next = move |window: &mut Window, cx: &mut App| {
            let _guard_alive = &guard;
            let initial = slot.borrow_mut().take();
            let mut dialog = initial.unwrap_or_else(|| factory.as_ref()(window, cx));
            dialog.close_state = close_state.clone();
            if let Some(state) = &dialog.close_state
                && !window.has_active_dialog(cx)
            {
                let state = state.clone();
                window.defer(cx, move |window, cx| state.fire(window, cx));
            }
            debug_assert_eq!(dialog.variant, variant);
            debug_assert_eq!(dialog.id, id);
            dialog
        };
        match variant {
            DialogVariant::Form => {
                self.open_dialog(cx, move |dialog, window, cx| {
                    next(window, cx).build_form(dialog, window, cx, discard.clone())
                });
            }
            DialogVariant::Confirm | DialogVariant::Destructive => {
                self.open_alert_dialog(cx, move |alert, window, cx| {
                    next(window, cx).build_alert(alert, window, cx)
                });
            }
        }
    }
}

fn save_discard_action() -> SharedString {
    SharedString::from(t!("shell.dialog.discard_action").into_owned())
}

fn open_discard_dialog(
    window: &mut Window,
    cx: &mut App,
    pending: Rc<Cell<bool>>,
    cancel: Option<Rc<DialogCancel>>,
    on_close: Option<Rc<DialogClosed>>,
    close_state: Option<DialogCloseState>,
) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        let cancel = cancel.clone();
        let cancel_pending = pending.clone();
        let close_pending = pending.clone();
        let confirm_pending = pending.clone();
        let confirm_close = on_close.clone();
        let confirm_close_state = close_state.clone();
        alert
            .title(SharedString::from(
                t!("shell.dialog.discard_title").into_owned(),
            ))
            .description(SharedString::from(
                t!("shell.dialog.discard_description").into_owned(),
            ))
            .show_cancel(true)
            .ok_text(save_discard_action())
            .cancel_text(SharedString::from(t!("shell.action.cancel").into_owned()))
            .ok_variant(ButtonVariant::Danger)
            .on_cancel(move |_, _, _| {
                cancel_pending.set(false);
                true
            })
            .on_close(move |_, _, _| {
                close_pending.set(false);
            })
            .on_ok(move |event, window, cx| {
                confirm_pending.set(false);
                if let Some(handler) = &cancel {
                    (handler.as_ref())(event, window, cx);
                }
                let pending = confirm_pending.clone();
                let on_close = confirm_close.clone();
                let close_state = confirm_close_state.clone();
                window.defer(cx, move |window, cx| {
                    pending.set(false);
                    window.close_dialog(cx);
                    window.close_dialog(cx);
                    if let Some(state) = &close_state {
                        state.fire(window, cx);
                    } else if let Some(handler) = &on_close {
                        (handler.as_ref())(window, cx);
                    }
                });
                false
            })
    });
}

fn clamp_dialog_width(
    theme: &AppTheme,
    size: DialogSize,
    custom_width: Option<Pixels>,
    viewport_width: Pixels,
) -> Pixels {
    let layout = &theme.style.layout;
    let preferred = custom_width.unwrap_or(match size {
        DialogSize::Small => layout.dialog_sm,
        DialogSize::Medium => layout.dialog_md,
        DialogSize::Large => layout.dialog_lg,
        DialogSize::Preview => {
            (viewport_width - layout.overlay_edge_margin * 2.).min(layout.browse_max_width)
        }
    });
    let available = (viewport_width - layout.overlay_edge_margin * 2.).max(Pixels::ZERO);
    preferred.min(available)
}

pub(crate) fn dialog_chrome_size(theme: &AppTheme) -> gpui_kit::Size<Pixels> {
    let size = theme.style.default_size;
    let dialog = &theme.style.dialog;
    let border = theme.style.border.width;
    let gap = theme.style.space.control_gap;
    let title = theme
        .style
        .typography(TypographyRole::ModalTitle, size)
        .line_height;
    let footer =
        theme.style.size_metrics(size).button_height + dialog.footer_padding_y * 2. + border;
    gpui_kit::Size {
        width: dialog.header_padding_x * 2.,
        height: border * 2.
            + dialog.header_padding_y
            + title
            + gap
            + dialog.header_padding_y.max(gap)
            + footer,
    }
}

fn dialog_top_margin(theme: &AppTheme, viewport_height: Pixels) -> Pixels {
    theme
        .style
        .layout
        .page_padding_top
        .max(viewport_height * 0.15)
}

fn dialog_max_height(theme: &AppTheme, viewport_height: Pixels) -> Pixels {
    (viewport_height
        - dialog_top_margin(theme, viewport_height)
        - theme.style.layout.overlay_edge_margin)
        .max(Pixels::ZERO)
}

pub(crate) fn dialog_body_max_height_within(
    theme: &AppTheme,
    viewport_height: Pixels,
    max_height: Option<Pixels>,
) -> Pixels {
    let available = match max_height {
        Some(max_height) => dialog_max_height(theme, viewport_height).min(max_height),
        None => dialog_max_height(theme, viewport_height),
    };
    (available - dialog_chrome_size(theme).height).max(Pixels::ZERO)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CancelOutcome {
    Close,
    VetoToDiscard,
    VetoWhileDiscardPending,
}

fn cancel_outcome(dirty: bool, discard_pending: bool) -> CancelOutcome {
    match (dirty, discard_pending) {
        (false, _) => CancelOutcome::Close,
        (true, false) => CancelOutcome::VetoToDiscard,
        (true, true) => CancelOutcome::VetoWhileDiscardPending,
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{
        AppDialog, AppDialogWindowExt, CancelOutcome, DialogActions, DialogSize, DialogVariant,
        cancel_outcome, clamp_dialog_width, dialog_body_max_height_within, dialog_max_height,
        dialog_top_margin,
    };
    use crate::design::action_button;
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, ElementId, FocusHandle, InteractiveElement as _,
        IntoElement, Modifiers, ParentElement as _, Render, ScrollDelta, ScrollEvent, Styled as _,
        TestAppContext, TestSupportExt as _, Window, div, point, px,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    struct FocusableDialogHost {
        focus: FocusHandle,
    }

    impl Render for FocusableDialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("dialog-focus-host")
                .size_full()
                .track_focus(&self.focus)
        }
    }

    #[test]
    fn width_clamps_to_margins() {
        let theme = theme();
        let margin = theme.style.layout.overlay_edge_margin;
        assert_eq!(
            clamp_dialog_width(&theme, DialogSize::Small, None, px(960.)),
            theme.style.layout.dialog_sm.min(px(960.) - margin * 2.)
        );
        assert_eq!(
            clamp_dialog_width(&theme, DialogSize::Large, None, px(400.)),
            px(400.) - margin * 2.
        );
        assert_eq!(
            clamp_dialog_width(&theme, DialogSize::Medium, Some(px(720.)), px(960.)),
            px(720.)
        );
        assert_eq!(
            clamp_dialog_width(&theme, DialogSize::Medium, Some(px(720.)), px(400.)),
            px(400.) - margin * 2.
        );
    }

    #[test]
    fn dialog_height_keeps_the_top_and_bottom_margins() {
        let theme = theme();
        let viewport = px(700.);
        let top = dialog_top_margin(&theme, viewport);
        assert!((top / px(1.) - 105.).abs() < 0.001);
        assert_eq!(
            dialog_max_height(&theme, viewport),
            viewport - top - theme.style.layout.overlay_edge_margin
        );
        assert!(
            dialog_body_max_height_within(&theme, viewport, None)
                < dialog_max_height(&theme, viewport),
            "the body leaves room for the dialog title and footer"
        );
    }

    #[test]
    fn dialog_max_height_caps_the_body_below_the_requested_surface() {
        let theme = theme();
        let viewport = px(700.);
        let capped = dialog_body_max_height_within(&theme, viewport, Some(px(320.)));
        assert!(capped > px(0.));
        assert!(capped < dialog_body_max_height_within(&theme, viewport, None));
    }

    #[test]
    fn dirty_cancel_requires_affirmative_discard() {
        assert_eq!(cancel_outcome(false, false), CancelOutcome::Close);
        assert_eq!(cancel_outcome(true, false), CancelOutcome::VetoToDiscard);
        assert_eq!(
            cancel_outcome(true, true),
            CancelOutcome::VetoWhileDiscardPending
        );
    }

    #[test]
    fn destructive_cancel_never_submits() {
        for pending in [false, true] {
            assert_ne!(
                cancel_outcome(true, pending),
                CancelOutcome::Close,
                "a dirty destructive dialog must veto close"
            );
        }
        assert_eq!(cancel_outcome(false, false), CancelOutcome::Close);
    }

    #[gpui_kit::test]
    fn tall_dialog_body_scrolls_under_the_fixed_title_and_footer(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("tall-form")
                    .title("Edit")
                    .size(DialogSize::Large)
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(
                        div()
                            .debug_selector(|| "body-probe".into())
                            .h(px(1200.))
                            .child("body"),
                    )
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        let before = window
            .debug_bounds("body-probe")
            .expect("body probe is rendered");
        window.simulate_event(ScrollEvent {
            position: before.center(),
            delta: ScrollDelta::Lines(point(0., -5.)),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        let after = window
            .debug_bounds("body-probe")
            .expect("body probe is rendered");
        assert!(after.top() < before.top(), "the dialog body did not scroll");
    }

    #[gpui_kit::test]
    fn dirty_cancel_vetoes_until_affirmative_discard(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let cancelled = Rc::new(Cell::new(0));
        let confirmed = Rc::new(Cell::new(0));
        let cancel_build = cancelled.clone();
        let confirm_build = confirmed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("dirty-form")
                    .title("Edit")
                    .dirty(true)
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(div().child("body"))
                    .on_confirm({
                        let confirmed = confirm_build.clone();
                        move |_, _, _| {
                            confirmed.set(confirmed.get() + 1);
                            true
                        }
                    })
                    .on_cancel({
                        let cancelled = cancel_build.clone();
                        move |_, _, _| cancelled.set(cancelled.get() + 1)
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(cancelled.get(), 1);
        assert_eq!(confirmed.get(), 0);
    }

    #[gpui_kit::test]
    fn clean_cancel_dispatches_once_and_closes(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let cancelled = Rc::new(Cell::new(0));
        let cancelled_build = cancelled.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("clean-form")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel"))
                    .on_cancel({
                        let cancelled = cancelled_build.clone();
                        move |_, _, _| cancelled.set(cancelled.get() + 1)
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(cancelled.get(), 1);
    }

    #[gpui_kit::test]
    fn on_close_runs_once_for_cancel_confirm_and_discard(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let closed = Rc::new(Cell::new(0));
        let cancel_closed = closed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                let closed = cancel_closed.clone();
                AppDialog::new("close-cancel")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel"))
                    .on_close(move |_, _| closed.set(closed.get() + 1))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        assert_eq!(closed.get(), 1);
        window
            .cx
            .background_executor
            .advance_clock(std::time::Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();

        let confirm_closed = closed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                let closed = confirm_closed.clone();
                AppDialog::new("close-confirm")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .on_confirm(|_, _, _| true)
                    .on_close(move |_, _| closed.set(closed.get() + 1))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        assert_eq!(closed.get(), 2);
        window
            .cx
            .background_executor
            .advance_clock(std::time::Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();

        let discard_closed = closed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                let closed = discard_closed.clone();
                AppDialog::new("close-discard")
                    .title("Edit")
                    .dirty(true)
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(div().child("body"))
                    .on_close(move |_, _| closed.set(closed.get() + 1))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        assert_eq!(closed.get(), 3);
    }

    #[gpui_kit::test]
    fn clean_scrim_click_closes_once(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let cancelled = Rc::new(Cell::new(0));
        let cancelled_build = cancelled.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("scrim-form")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel"))
                    .on_cancel({
                        let cancelled = cancelled_build.clone();
                        move |_, _, _| cancelled.set(cancelled.get() + 1)
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_click(point(px(4.), px(300.)), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(cancelled.get(), 1);
    }

    #[gpui_kit::test]
    fn confirm_runs_once_and_closes(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let confirmed = Rc::new(Cell::new(0));
        let confirmed_build = confirmed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("confirm-form")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .on_confirm({
                        let confirmed = confirmed_build.clone();
                        move |_, _, _| {
                            confirmed.set(confirmed.get() + 1);
                            true
                        }
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(confirmed.get(), 1);
    }

    #[gpui_kit::test]
    fn enter_on_a_fresh_destructive_dialog_cancels(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let confirmed = Rc::new(Cell::new(0));
        let cancelled = Rc::new(Cell::new(0));
        let confirmed_build = confirmed.clone();
        let cancelled_build = cancelled.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                let confirmed = confirmed_build.clone();
                let cancelled = cancelled_build.clone();
                AppDialog::new("destructive-enter")
                    .variant(DialogVariant::Destructive)
                    .title("Delete")
                    .actions(DialogActions::new().cancel("Cancel").primary("Delete"))
                    .on_confirm(move |_, _, _| {
                        confirmed.set(confirmed.get() + 1);
                        true
                    })
                    .on_cancel(move |_, _, _| cancelled.set(cancelled.get() + 1))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        assert_eq!((confirmed.get(), cancelled.get()), (0, 1));
    }

    #[gpui_kit::test]
    fn cancel_button_closes_dialog_when_focus_is_outside(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let external = cx.update(|cx| cx.focus_handle());
        let (_, window) = cx.add_window_view({
            let external = external.clone();
            move |window, cx| {
                let host = cx.new(|_| FocusableDialogHost {
                    focus: external.clone(),
                });
                Root::new(host, window, cx)
            }
        });
        let cancelled = Rc::new(Cell::new(0));
        let cancelled_build = cancelled.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("outside-focus-cancel")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel"))
                    .on_cancel({
                        let cancelled = cancelled_build.clone();
                        move |_, _, _| cancelled.set(cancelled.get() + 1)
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            external.focus(window, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(external.is_focused(window));
            window.click("outside-focus-cancel-cancel", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(cancelled.get(), 1);
    }

    #[gpui_kit::test]
    fn primary_button_confirms_dialog_when_focus_is_outside(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let external = cx.update(|cx| cx.focus_handle());
        let (_, window) = cx.add_window_view({
            let external = external.clone();
            move |window, cx| {
                let host = cx.new(|_| FocusableDialogHost {
                    focus: external.clone(),
                });
                Root::new(host, window, cx)
            }
        });
        let confirmed = Rc::new(Cell::new(0));
        let confirmed_build = confirmed.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("outside-focus-confirm")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .on_confirm({
                        let confirmed = confirmed_build.clone();
                        move |_, _, _| {
                            confirmed.set(confirmed.get() + 1);
                            true
                        }
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            external.focus(window, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(external.is_focused(window));
            window.click("outside-focus-confirm-primary", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert_eq!(confirmed.get(), 1);
    }

    #[gpui_kit::test]
    fn form_hint_renders_with_the_dialog_body(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("hinted-form")
                    .title("Edit")
                    .hint("You can change this later")
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(div().h(px(80.)))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window
                .find(ElementId::NamedChild(
                    Arc::new(ElementId::Name("hinted-form".into())),
                    "hint".into(),
                ))
                .bounds();
        });
    }

    #[gpui_kit::test]
    fn form_body_uses_the_dialog_padding_tokens(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("padded-form")
                    .title("Edit")
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(div().id("body-probe").test_support().h(px(40.)))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        let theme = theme();
        let padding = theme.style.dialog.body_padding;
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let body = window
                .find(ElementId::NamedChild(
                    Arc::new(ElementId::Name("padded-form".into())),
                    "body".into(),
                ))
                .bounds();
            let probe = window.find("body-probe").bounds();
            let top_gap = probe.origin.y - body.origin.y;
            let bottom_gap = body.origin.y + body.size.height - probe.origin.y - probe.size.height;
            assert!(((top_gap - padding) / px(1.)).abs() < 0.5);
            assert!(((bottom_gap - padding) / px(1.)).abs() < 0.5);
        });
    }

    #[gpui_kit::test]
    fn alert_dialog_uses_the_alert_padding_and_gap(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("padded-alert")
                    .variant(DialogVariant::Confirm)
                    .title("Delete")
                    .subtitle("This cannot be undone")
                    .actions(DialogActions::new().cancel("Cancel").primary("Delete"))
                    .child(div().w_full().id("alert-probe").test_support().h(px(20.)))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        let theme = theme();
        let padding = theme.style.dialog.alert_padding;
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let probe = window.find("alert-probe").bounds();
            let primary = window.find("padded-alert-primary").bounds();
            let surface = window.find("surface").bounds();
            let border = theme.style.border.width;
            assert!(((probe.origin.x - surface.origin.x - border - padding) / px(1.)).abs() < 0.5);
            assert!(
                ((surface.origin.x + surface.size.width
                    - border
                    - padding
                    - primary.origin.x
                    - primary.size.width)
                    / px(1.))
                .abs()
                    < 0.5
            );
            assert!(
                ((surface.origin.y + surface.size.height
                    - border
                    - padding
                    - primary.origin.y
                    - primary.size.height)
                    / px(1.))
                .abs()
                    < 0.5
            );
        });
        let tokens = theme.style.dialog.clone();
        assert_eq!(tokens.alert_padding, px(20.));
        assert_eq!(tokens.alert_gap, px(14.));
        assert_eq!(tokens.header_padding_x, px(16.));
        assert_eq!(tokens.header_padding_y, px(12.));
        assert_eq!(tokens.body_padding, px(16.));
        assert_eq!(tokens.footer_padding_x, px(16.));
        assert_eq!(tokens.footer_padding_y, px(12.));
        assert_eq!(tokens.action_gap, px(8.));
    }

    #[gpui_kit::test]
    fn dialog_max_height_caps_the_surface(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                AppDialog::new("capped-form")
                    .title("Edit")
                    .max_h(px(360.))
                    .actions(DialogActions::new().cancel("Cancel").primary("Save"))
                    .child(div().h(px(1200.)))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let surface = window.find("surface").bounds();
            assert!(surface.size.height <= px(361.));
            assert!(surface.size.height > px(300.));
        });
    }

    #[gpui_kit::test]
    fn footer_keeps_the_leading_button_on_the_left(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, cx| {
                AppDialog::new("leading-form")
                    .title("Edit")
                    .actions(
                        DialogActions::new()
                            .leading(action_button("dialog-leading", true, cx).label("Later"))
                            .cancel("Cancel")
                            .primary("Save"),
                    )
                    .child(div().h(px(80.)))
            });
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let leading = window.find("dialog-leading").bounds();
            let cancel = window.find("leading-form-cancel").bounds();
            let primary = window.find("leading-form-primary").bounds();
            assert!(leading.origin.x < cancel.origin.x);
            assert!(cancel.origin.x < primary.origin.x);
            let leading_center = leading.center().y;
            let cancel_center = cancel.center().y;
            assert!(((leading_center - cancel_center) / px(1.)).abs() < 0.5);
        });
    }
}
