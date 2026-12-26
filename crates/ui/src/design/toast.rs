use std::any::TypeId;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{
    Root, RootPlugin, Toast as BaseToast, ToastManager, ToastMotion, ToastOptions, ToastStack,
    ToastStackState, ToastTransitionStatus, active_focus_trap, h_flex, motion::TransitionState,
    v_flex,
};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Disableable, Icon, Sizable as _, Size, WindowExt as _, label::Label};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, deferred, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept, status};
use super::status::StatusTone;
use super::surface::{Surface, SurfaceVariant};
use super::{IconButton, action_button, action_button_sized, typography};
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

const INFO_TIMEOUT: Duration = Duration::from_secs(5);
const ERROR_TIMEOUT: Duration = Duration::from_secs(8);
const UNDO_TIMEOUT: Duration = Duration::from_secs(8);
const CLOCK_INTERVAL: Duration = Duration::from_millis(50);
const PAUSED_CLOCK_INTERVAL: Duration = Duration::from_secs(1);
const TOAST_LIMIT: usize = 3;
const OVERLAY_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY - 1;

type ToastCallback = dyn Fn(&mut Window, &mut App);
type ToastContent = Box<dyn Fn(&App) -> AnyElement>;

#[derive(Clone, PartialEq, Eq)]
enum ToastId {
    Key(TypeId, ElementId),
    Sequence(u64),
}

enum ToastStatus {
    Info,
    Success,
    Error,
}

struct ToastAction {
    label: SharedString,
    run: Rc<ToastCallback>,
}

#[cfg(test)]
impl Toast {
    pub(crate) fn message_text(&self) -> String {
        self.message.to_string()
    }

    pub(crate) fn action_labels(&self) -> Vec<String> {
        self.actions
            .iter()
            .map(|action| action.label.to_string())
            .collect()
    }
}

pub(crate) struct Toast {
    message: SharedString,
    status: ToastStatus,
    id: Option<ToastId>,
    actions: Vec<ToastAction>,
    content: Option<ToastContent>,
    on_close: Option<Box<ToastCallback>>,
    autohide: bool,
    copy_text: Option<SharedString>,
    copy_button_id: Option<ElementId>,
}

impl Toast {
    fn new(message: impl Into<SharedString>, status: ToastStatus) -> Self {
        Self {
            message: message.into(),
            status,
            id: None,
            actions: Vec::new(),
            content: None,
            on_close: None,
            autohide: true,
            copy_text: None,
            copy_button_id: None,
        }
    }

    pub(crate) fn info(message: impl Into<SharedString>) -> Self {
        Self::new(message, ToastStatus::Info)
    }

    pub(crate) fn success(message: impl Into<SharedString>) -> Self {
        Self::new(message, ToastStatus::Success)
    }

    pub(crate) fn error(message: impl Into<SharedString>) -> Self {
        Self::new(message, ToastStatus::Error)
    }

    pub(crate) fn id1<T: 'static>(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(ToastId::Key(TypeId::of::<T>(), id.into()));
        self
    }

    pub(crate) fn autohide(mut self, autohide: bool) -> Self {
        self.autohide = autohide;
        self
    }

    pub(crate) fn action(
        mut self,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.actions.push(ToastAction {
            label: label.into(),
            run: Rc::new(run),
        });
        self
    }

    pub(crate) fn content(mut self, content: impl Fn(&App) -> AnyElement + 'static) -> Self {
        self.content = Some(Box::new(content));
        self
    }

    pub(crate) fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(on_close));
        self
    }

    pub(crate) fn copy_text(mut self, text: impl Into<SharedString>) -> Self {
        self.copy_text = Some(text.into());
        self
    }

    pub(crate) fn copy_button_id(mut self, id: impl Into<ElementId>) -> Self {
        self.copy_button_id = Some(id.into());
        self
    }

    pub(crate) fn push(self, window: &mut Window, cx: &mut App) {
        let Some(stack) = window
            .root::<Root>()
            .flatten()
            .and_then(|root| root.read(cx).plugin::<ToastLayer>())
        else {
            logging::warn!("toast layer unavailable");
            return;
        };
        stack.update(cx, |stack, cx| stack.push(self, window, cx));
    }

    fn timeout(&self) -> Option<Duration> {
        if !self.autohide {
            return None;
        }
        match (&self.status, !self.actions.is_empty()) {
            (ToastStatus::Info | ToastStatus::Success, true) => Some(UNDO_TIMEOUT),
            (ToastStatus::Info | ToastStatus::Success, false) => Some(INFO_TIMEOUT),
            (ToastStatus::Error, true) => None,
            (ToastStatus::Error, false) => Some(ERROR_TIMEOUT),
        }
    }
}

struct ToastEntry {
    toast: Toast,
    element_id: ElementId,
    focus: FocusHandle,
    trigger: Option<FocusHandle>,
    fade: TransitionState<f32>,
}

pub(crate) struct ToastLayer {
    entries: ToastManager<ToastId, ToastEntry>,
    stack: ToastStackState,
    focus: FocusHandle,
    next_sequence: u64,
    advancing: bool,
    _escape: Subscription,
    _blur: Subscription,
}

impl ToastLayer {
    pub(crate) fn register(cx: &mut App) {
        Root::register_plugin(cx, Self::new);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let handle = window.window_handle();
        let layer = cx.weak_entity();
        let motion = toast_motion(cx.global::<AppTheme>());
        let focus = cx.focus_handle();
        let escape = App::observe_keystrokes(cx, move |event, window, cx| {
            if window.window_handle() == handle
                && event.action.is_none()
                && !event.keystroke.modifiers.modified()
                && event.keystroke.key == "escape"
                && !window.has_active_dialog(cx)
                && !window.has_active_sheet(cx)
                && active_focus_trap(window, cx).is_none()
                && let Some(layer) = layer.upgrade()
            {
                layer.update(cx, |layer, cx| layer.dismiss_top(window, cx));
            }
        });
        let blur = cx.on_blur(&focus, window, |layer, window, cx| {
            layer.resume_clock_if_needed(window, cx);
        });
        Self {
            entries: ToastManager::new(motion),
            stack: ToastStackState::default(),
            focus,
            next_sequence: 0,
            advancing: false,
            _escape: escape,
            _blur: blur,
        }
    }

    fn push(&mut self, mut toast: Toast, window: &mut Window, cx: &mut Context<Self>) {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        let id = toast.id.take().unwrap_or(ToastId::Sequence(sequence));
        let trigger = window
            .focused(cx)
            .filter(|focus| !self.focus.contains(focus, window));
        let (element_id, focus, trigger) = self.entries.get(&id).map_or_else(
            || {
                (
                    ElementId::NamedInteger("toast".into(), sequence),
                    cx.focus_handle(),
                    trigger.clone(),
                )
            },
            |entry| {
                (
                    entry.element_id.clone(),
                    entry.focus.clone(),
                    trigger.clone().or_else(|| entry.trigger.clone()),
                )
            },
        );
        let timeout = toast.timeout();
        if self.entries.is_empty() {
            self.entries = ToastManager::new(toast_motion(cx.global::<AppTheme>()));
        }
        let fade = TransitionState::default();
        fade.sample(
            0.,
            motion::transition_policy(
                MotionDuration::Instant,
                MotionEasing::Linear,
                MotionChannel::Opacity,
                cx,
            ),
            window,
            cx,
        );
        self.entries.push(
            id,
            ToastEntry {
                toast,
                element_id,
                focus,
                trigger,
                fade,
            },
            ToastOptions { timeout },
            cx.background_executor().now(),
        );
        self.start_clock(window, cx);
        cx.notify();
    }

    fn dismiss_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = || {
            self.entries
                .iter()
                .rev()
                .filter(|(_, _, phase)| *phase != ToastTransitionStatus::Ending)
        };
        let id = active()
            .find(|(_, entry, _)| entry.focus.contains_focused(window, cx))
            .or_else(|| active().next())
            .map(|(id, _, _)| id.clone());
        if let Some(id) = id {
            self.dismiss(&id, window, cx);
        }
    }

    fn dismiss(&mut self, id: &ToastId, window: &mut Window, cx: &mut Context<Self>) {
        if self.entries.dismiss(id, cx.background_executor().now()) {
            if let Some(entry) = self.entries.get(id)
                && entry.focus.contains_focused(window, cx)
            {
                if let Some(trigger) = &entry.trigger
                    && trigger.is_rendered(window)
                {
                    trigger.focus(window, cx);
                } else {
                    window.blur(cx);
                }
            }
            self.start_clock(window, cx);
            cx.notify();
        }
    }

    fn resume_clock_if_needed(&mut self, window: &Window, cx: &mut Context<Self>) {
        let needs_clock = self.entries.iter().any(|(_, entry, phase)| {
            phase != ToastTransitionStatus::Present || entry.toast.timeout().is_some()
        });
        if needs_clock {
            self.start_clock(window, cx);
        }
    }

    fn start_clock(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.advancing {
            return;
        }
        self.advancing = true;
        cx.spawn_in(window, async move |layer, cx| {
            loop {
                let clock = layer.update_in(cx, |layer, window, cx| {
                    let paused =
                        layer.stack.is_expanded() || layer.focus.contains_focused(window, cx);
                    let transitioning = layer
                        .entries
                        .iter()
                        .any(|(_, _, phase)| phase != ToastTransitionStatus::Present);
                    paused && !transitioning
                });
                let interval = match clock {
                    Ok(true) => PAUSED_CLOCK_INTERVAL,
                    _ => CLOCK_INTERVAL,
                };
                cx.background_executor().timer(interval).await;
                let advancing = layer.update_in(cx, |layer, window, cx| {
                    layer.advance(window, cx);
                    layer.advancing = layer.entries.iter().any(|(_, entry, phase)| {
                        phase != ToastTransitionStatus::Present || entry.toast.timeout().is_some()
                    });
                    layer.advancing
                });
                if !matches!(advancing, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paused = self.stack.is_expanded() || self.focus.contains_focused(window, cx);
        let changes = self.entries.advance(cx.background_executor().now(), paused);
        if changes.changed {
            cx.notify();
        }
        if self.entries.is_empty() {
            self.stack = ToastStackState::default();
        }
        for (_, entry) in changes.removed {
            if let Some(on_close) = entry.toast.on_close {
                window.defer(cx, on_close);
            }
        }
    }

    fn card(
        id: &ToastId,
        entry: &ToastEntry,
        phase: ToastTransitionStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let tone = match entry.toast.status {
            ToastStatus::Info => StatusTone::Info,
            ToastStatus::Success => StatusTone::Success,
            ToastStatus::Error => StatusTone::Danger,
        };
        let color = tone.color(theme);
        let icon = status(tone);
        let metrics = theme.style.size_metrics(Size::Small);
        let closing = phase == ToastTransitionStatus::Ending;
        let is_error = matches!(entry.toast.status, ToastStatus::Error);
        let close = {
            let id = id.clone();
            cx.listener(move |layer, _, window, cx| {
                cx.stop_propagation();
                layer.dismiss(&id, window, cx);
            })
        };
        let parent_id = Arc::new(entry.element_id.clone());
        let card = BaseToast::new(ElementId::NamedChild(
            parent_id.clone(),
            "toast-card".into(),
        ))
        .transition_status(phase)
        .aria_label(entry.toast.message.clone())
        .track_focus(&entry.focus)
        .occlude()
        .flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .px(theme.style.space.panel_padding)
        .py(theme.style.space.panel_padding)
        .child(
            h_flex()
                .h(metrics.button_height)
                .flex_shrink_0()
                .child(Icon::new(icon).with_size(metrics.icon).text_color(color)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(if is_error {
                    typography(
                        Label::new(entry.toast.message.clone())
                            .id(ElementId::NamedChild(parent_id.clone(), "toast-message".into()))
                            .selectable(true),
                        TypographyRole::Control,
                        Size::Small,
                        cx,
                    )
                    .w_full()
                    .min_w_0()
                    .into_any_element()
                } else {
                    typography(div(), TypographyRole::Control, Size::Small, cx)
                        .child(entry.toast.message.clone())
                        .into_any_element()
                })
                .children(entry.toast.content.as_ref().map(|content| content(cx)))
                .when(!entry.toast.actions.is_empty(), |body| {
                    body.child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .children(entry.toast.actions.iter().enumerate().map(
                                |(index, action)| {
                                    let run = action.run.clone();
                                    let child_id: SharedString = if index == 0 {
                                        SharedString::from("toast-action")
                                    } else {
                                        SharedString::from(format!("toast-action-{index}"))
                                    };
                                    action_button(
                                        ElementId::NamedChild(parent_id.clone(), child_id),
                                        !closing,
                                        cx,
                                    )
                                    .cursor_default()
                                    .small()
                                    .self_start()
                                    .label(action.label.clone())
                                    .on_click(move |_, window, cx| run(window, cx))
                                },
                            )),
                    )
                }),
        )
        .when(is_error, |card| {
            let copy_id = entry
                .toast
                .copy_button_id
                .clone()
                .unwrap_or_else(|| ElementId::NamedChild(parent_id.clone(), "toast-copy".into()));
            let copy_payload = entry
                .toast
                .copy_text
                .as_ref()
                .unwrap_or(&entry.toast.message)
                .to_string();
            card.child(
                div().flex_shrink_0().child(
                    IconButton::new(copy_id, concept(Concept::Copy), t!("shell.action.copy"))
                        .with_size(Size::Small)
                        .confirming(concept(Concept::Copied))
                        .disabled(closing)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_payload.clone()));
                        }),
                ),
            )
        })
        .child(
            action_button_sized(
                ElementId::NamedChild(parent_id.clone(), "toast-close".into()),
                !closing,
                Size::Small,
                cx,
            )
            .ghost()
            .icon(concept(Concept::Close))
            .tooltip(t!("shell.action.close"))
            .accessibility_label(t!("shell.action.close"))
            .cursor_default()
            .flex_shrink_0()
            .on_click(close),
        )
        .on_aux_click(cx.listener({
            let id = id.clone();
            move |layer, event: &ClickEvent, window, cx| {
                if event.is_middle_click() {
                    layer.dismiss(&id, window, cx);
                }
            }
        }));

        let card = Surface::new()
            .variant(SurfaceVariant::Floating)
            .padding(Pixels::ZERO)
            .child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .child(
                        div()
                            .w(theme.style.border.width * 3.)
                            .flex_shrink_0()
                            .rounded_l(theme.style.radius.md)
                            .bg(color),
                    )
                    .child(card),
            );

        let (duration, easing) = if !window.is_window_active() {
            (MotionDuration::Instant, MotionEasing::Linear)
        } else if closing {
            (MotionDuration::Fast, MotionEasing::Exit)
        } else {
            (MotionDuration::Normal, MotionEasing::Enter)
        };
        let opacity = entry.fade.sample(
            if closing { 0. } else { 1. },
            motion::transition_policy(duration, easing, MotionChannel::Opacity, cx),
            window,
            cx,
        );
        div().opacity(opacity.value).child(card).into_any_element()
    }
}

fn toast_motion(theme: &AppTheme) -> ToastMotion {
    let motion = theme.style.motion;
    ToastMotion {
        duration: motion.normal,
        exit_duration: motion.fast,
        collapsed_peek: motion.distance_short,
        expanded_gap: motion.distance_short,
        collapsed_scale_step: 0.05,
        collapsed_visible: TOAST_LIMIT,
    }
}

impl RootPlugin for ToastLayer {
    fn has_open_layers(&self, _: &App) -> bool {
        !self.entries.is_empty()
    }
}

impl Render for ToastLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let layout = theme.style.layout;
        let margin = layout.overlay_edge_margin;
        let visible = window.fully_visible_bounds();
        let viewport = window.viewport_size();
        let right_inset = viewport.width - visible.right();
        let bottom_inset = viewport.height - visible.bottom();
        let width = layout
            .dialog_sm
            .min((visible.size.width - margin * 2.).max(Pixels::ZERO));
        let stack = self.entries.visible(TOAST_LIMIT).fold(
            ToastStack::new("toast-stack", self.stack.clone())
                .focus_handle(self.focus.clone())
                .placement(Anchor::BottomRight)
                .motion(toast_motion(theme))
                .w(width),
            |stack, (id, entry, phase)| {
                stack.item(
                    entry.element_id.clone(),
                    Self::card(id, entry, phase, window, cx),
                )
            },
        );

        div().size_full().when(!self.entries.is_empty(), |layer| {
            layer.child(
                deferred(
                    div()
                        .id("toast-layer-host")
                        .absolute()
                        .bottom(bottom_inset + margin)
                        .right(right_inset + margin)
                        .on_hover(cx.listener(|layer, hovered: &bool, window, cx| {
                            if !*hovered {
                                layer.resume_clock_if_needed(window, cx);
                            }
                        }))
                        .child(stack),
                )
                .with_priority(OVERLAY_PRIORITY),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, ClipboardItem, Context, ElementId, FocusHandle,
        InteractiveElement as _, IntoElement, Render, Role, Styled as _, TestAppContext, Window,
        WindowBounds, WindowOptions, div, point, px, size,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{Toast, ToastLayer};

    struct Trigger(FocusHandle);

    impl Render for Trigger {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().track_focus(&self.0)
        }
    }

    fn toast_child(sequence: u64, name: &'static str) -> ElementId {
        ElementId::NamedChild(
            Arc::new(ElementId::NamedInteger("toast".into(), sequence)),
            name.into(),
        )
    }

    fn open_window(cx: &mut TestAppContext) -> (AnyWindowHandle, FocusHandle) {
        let opened = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            ToastLayer::register(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(960.), px(700.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|cx| Trigger(cx.focus_handle())),
            )
        });
        let (window, view) = cx
            .foreground_executor
            .block_test(opened)
            .expect("open toast test window");
        let trigger = cx.update(|cx| view.read(cx).0.clone());
        (window, trigger)
    }

    fn elapse(cx: &mut TestAppContext, duration: Duration) {
        cx.run_until_parked();
        cx.background_executor.advance_clock(duration);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn controls_use_the_pointer_and_close_restores_focus(cx: &mut TestAppContext) {
        let (window, trigger) = open_window(cx);
        let actions = Rc::new(Cell::new(0));
        let closes = Rc::new(Cell::new(0));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                trigger.focus(window, cx);
                let actions = actions.clone();
                let closes = closes.clone();
                Toast::success("Added to canvas")
                    .action("Undo", move |_, _| actions.set(actions.get() + 1))
                    .on_close(move |_, _| closes.set(closes.get() + 1))
                    .push(window, cx);
                window.render_frame(cx);
                assert!(trigger.is_focused(window));
            })
            .expect("push the toast");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                let card = window.find(toast_child(0, "toast-card"));
                assert_eq!(card.role(), Some(Role::Alert));
                assert_eq!(card.label(), Some("Added to canvas"));
            })
            .expect("verify the toast's semantics");
        for control in ["toast-action", "toast-close"] {
            window
                .update(cx, |_, window, cx| {
                    window.hover(toast_child(0, control), cx);
                    assert_eq!(
                        window.find(toast_child(0, control)).role(),
                        Some(Role::Button)
                    );
                })
                .expect("hover a toast control");
            cx.update(|cx| {
                assert_eq!(
                    cx.debug_state()["windows"][0]["cursor_style"],
                    "Arrow",
                    "{control}"
                );
            });
        }
        window
            .update(cx, |_, window, cx| {
                window.click(toast_child(0, "toast-action"), cx);
                assert_eq!(actions.get(), 1);
                assert!(window.try_find(toast_child(0, "toast-card")).is_some());
                trigger.focus(window, cx);
                window.render_frame(cx);
                window.press("tab", cx);
                assert_eq!(
                    window.find(toast_child(0, "toast-action")).focused(),
                    Some(true)
                );
                window.press("escape", cx);
                assert!(trigger.is_focused(window));
            })
            .expect("interact with the toast");
        elapse(cx, Duration::from_millis(250));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(toast_child(0, "toast-card")).is_none());
                assert_eq!(closes.get(), 1);
            })
            .expect("verify dismissal");
    }

    #[gpui_kit::test]
    fn error_toasts_render_a_copy_button_for_their_message_or_report(cx: &mut TestAppContext) {
        let (window, _) = open_window(cx);
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                Toast::error("Request failed").push(window, cx);
                Toast::error("Title")
                    .copy_text("Full report")
                    .copy_button_id("custom-copy")
                    .push(window, cx);
                window.render_frame(cx);
            })
            .expect("push error toasts");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.hover(toast_child(0, "toast-copy"), cx);
                assert_eq!(
                    window.find(toast_child(0, "toast-copy")).role(),
                    Some(Role::Button)
                );
            })
            .expect("hover the error toast copy control");
        cx.update(|cx| {
            assert_eq!(
                cx.debug_state()["windows"][0]["cursor_style"],
                "Arrow",
                "toast-copy"
            );
        });
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                window.click(toast_child(0, "toast-copy"), cx);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("Request failed".to_owned())
                );
                window.click("custom-copy", cx);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("Full report".to_owned())
                );
                window.render_frame(cx);
                assert!(window.try_find(toast_child(0, "toast-message")).is_some());
                assert!(window.try_find(toast_child(1, "toast-message")).is_some());
                Toast::info("Saved").push(window, cx);
                Toast::success("Done").push(window, cx);
                window.render_frame(cx);
            })
            .expect("verify error toast copy controls");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(toast_child(2, "toast-card")).is_some());
                assert!(window.try_find(toast_child(3, "toast-card")).is_some());
                assert!(window.try_find(toast_child(2, "toast-copy")).is_none());
                assert!(window.try_find(toast_child(3, "toast-copy")).is_none());
                assert!(window.try_find(toast_child(1, "toast-message")).is_some());
                assert!(window.try_find(toast_child(2, "toast-message")).is_none());
                assert!(window.try_find(toast_child(3, "toast-message")).is_none());
            })
            .expect("verify info and success toasts have no copy control");
    }

    #[gpui_kit::test]
    fn closing_error_toast_disables_its_copy_control(cx: &mut TestAppContext) {
        let (window, _) = open_window(cx);
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                Toast::error("Request failed").push(window, cx);
                window.render_frame(cx);
            })
            .expect("push the error toast");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                window.click(toast_child(0, "toast-close"), cx);
                window.render_frame(cx);
                cx.write_to_clipboard(ClipboardItem::new_string("sentinel".to_owned()));
                window.click(toast_child(0, "toast-copy"), cx);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("sentinel".to_owned())
                );
            })
            .expect("verify the closing toast ignores copy");
    }

    #[gpui_kit::test]
    fn keyed_toasts_replace_and_unkeyed_toasts_expire(cx: &mut TestAppContext) {
        let (window, _) = open_window(cx);
        window
            .update(cx, |_, window, cx| {
                Toast::error("First").id1::<ErrorKey>(1).push(window, cx);
                Toast::info("Temporary").push(window, cx);
                Toast::error("Updated")
                    .id1::<ErrorKey>(1)
                    .autohide(false)
                    .push(window, cx);
                window.render_frame(cx);
            })
            .expect("push keyed and unkeyed toasts");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                let temporary = window.find(toast_child(1, "toast-card"));
                let updated = window.find(toast_child(0, "toast-card"));
                assert_eq!(temporary.label(), Some("Temporary"));
                assert_eq!(updated.label(), Some("Updated"));
            })
            .expect("verify stack order and replacement");

        elapse(cx, Duration::from_secs(5));
        elapse(cx, Duration::from_millis(250));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    window.find(toast_child(0, "toast-card")).label(),
                    Some("Updated")
                );
                window.click(toast_child(0, "toast-close"), cx);
            })
            .expect("close the persistent toast");
        elapse(cx, Duration::from_millis(250));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(toast_child(0, "toast-card")).is_none());
            })
            .expect("verify close button dismissal");
    }

    #[test]
    fn toast_timeouts_follow_tone_and_action() {
        assert_eq!(Toast::info("saved").timeout(), Some(Duration::from_secs(5)));
        assert_eq!(
            Toast::success("saved").timeout(),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            Toast::error("failed").timeout(),
            Some(Duration::from_secs(8))
        );
        assert_eq!(
            Toast::success("deleted")
                .action("Undo", |_, _| {})
                .timeout(),
            Some(Duration::from_secs(8))
        );
        assert_eq!(
            Toast::error("failed").action("Retry", |_, _| {}).timeout(),
            None
        );
        assert_eq!(Toast::info("stays").autohide(false).timeout(), None);
    }

    #[gpui_kit::test]
    fn undo_toast_pauses_while_hovered(cx: &mut TestAppContext) {
        let (window, _) = open_window(cx);
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                Toast::success("Deleted")
                    .action("Undo", |_, _| {})
                    .push(window, cx);
                window.render_frame(cx);
            })
            .expect("push the undo toast");
        elapse(cx, Duration::from_millis(450));
        window
            .update(cx, |_, window, cx| {
                window.hover(toast_child(0, "toast-card"), cx);
                window.render_frame(cx);
            })
            .expect("hover the toast");
        elapse(cx, Duration::from_secs(9));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(toast_child(0, "toast-card")).is_some());
            })
            .expect("verify the paused timer");

        window
            .update(cx, |_, window, cx| {
                window.simulate_mouse_move(point(px(1.), px(1.)), cx);
                window.render_frame(cx);
            })
            .expect("leave the toast");
        elapse(cx, Duration::from_secs(9));
        elapse(cx, Duration::from_millis(250));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(toast_child(0, "toast-card")).is_none());
            })
            .expect("verify the resumed timer");
    }

    struct ErrorKey;
}
