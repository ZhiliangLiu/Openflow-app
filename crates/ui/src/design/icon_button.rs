use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    RenderOnce, SharedString, Styled, Subscription, Transformation, Window, size,
};
use theme::{AppTheme, Elevation, FocusRingPlacement, StyleTheme};

use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

use super::scaled;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum IconButtonVariant {
    #[default]
    Ghost,
    Outline,
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

struct ButtonPress {
    pressed: bool,
    _activation: Subscription,
}

pub(super) fn tactile_press(
    button: Button,
    id: &ElementId,
    enabled: bool,
    raised: bool,
    scale_icon: bool,
    window: &mut Window,
    cx: &mut App,
) -> (Button, f32) {
    let theme = cx.global::<AppTheme>();
    if theme.style_theme != StyleTheme::Tactile {
        return (button, 1.);
    }
    let control_shadow = raised.then(|| theme.shadow(Elevation::Control));
    let state = window.use_keyed_state((id.clone(), "button-press"), cx, |window, cx| {
        let activation = cx.observe_window_activation(window, |state, window, cx| {
            if !window.is_window_active() && state.pressed {
                state.pressed = false;
                cx.notify();
            }
        });
        ButtonPress {
            pressed: false,
            _activation: activation,
        }
    });
    let active = window.is_window_active();
    let pressed = active && enabled && state.read(cx).pressed;
    let scale = if scale_icon {
        motion::transition(
            (id.clone(), "press-icon"),
            if pressed && !cx.reduce_motion() {
                0.94
            } else {
                1.
            },
            if !pressed && active && enabled {
                MotionDuration::Fast
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        )
    } else {
        1.
    };
    let release = {
        let state = state.clone();
        move |_: &gpui_kit::MouseUpEvent, _: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| {
                if state.pressed {
                    state.pressed = false;
                    cx.notify();
                }
            });
        }
    };
    let button = button
        .when_some(control_shadow, |button, shadow| {
            Styled::shadow(button, shadow).when(pressed, |button| button.shadow_none())
        })
        .when(enabled, |button| {
            button
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        state.pressed = true;
                        cx.notify();
                    });
                })
                .on_mouse_up(MouseButton::Left, release.clone())
                .on_mouse_up_out(MouseButton::Left, release)
        });
    (button, scale)
}

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    variant: IconButtonVariant,
    selected: bool,
    disabled: bool,
    shortcut: Option<Box<dyn Action>>,
    confirming: Option<Icon>,
    size: Option<Size>,
    on_click: Option<Rc<ClickHandler>>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            variant: IconButtonVariant::default(),
            selected: false,
            disabled: false,
            shortcut: None,
            confirming: None,
            size: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: IconButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn shortcut(mut self, action: &dyn Action) -> Self {
        self.shortcut = Some(action.boxed_clone());
        self
    }

    pub fn confirming(mut self, icon: impl Into<Icon>) -> Self {
        self.confirming = Some(icon.into());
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

impl Sizable for IconButton {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for IconButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for IconButton {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let button_size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(button_size);
        let height = scaled(metrics.button_height, cx);
        let hold = theme.style.motion.confirm_hold;
        let fast = theme.style.motion.fast;
        let mut button = Button::new(self.id.clone())
            .with_size(button_size)
            .size(height)
            .disabled(self.disabled)
            .focus_ring(false)
            .focus_visible(|style| {
                style.shadow(
                    theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel),
                )
            })
            .accessibility_label(self.label.clone())
            .selected(self.selected);
        let (pressed_button, press_scale) = tactile_press(
            button,
            &self.id,
            !self.disabled && self.on_click.is_some(),
            matches!(self.variant, IconButtonVariant::Outline),
            self.confirming.is_none(),
            window,
            cx,
        );
        button = pressed_button;
        let confirmation = self
            .confirming
            .as_ref()
            .map(|_| window.use_keyed_state((self.id.clone(), "confirming"), cx, |_, _| false));
        let confirmed = confirmation.as_ref().is_some_and(|state| *state.read(cx));
        let icon = match self.confirming {
            Some(confirming) => {
                let phase = motion::transition(
                    (self.id, "confirmation-icon"),
                    if confirmed { 1.0 } else { 0.0 },
                    if confirmed && window.is_window_active() {
                        MotionDuration::Fast
                    } else {
                        MotionDuration::Instant
                    },
                    MotionEasing::Move,
                    MotionChannel::Spatial,
                    window,
                    cx,
                );
                let (show_confirmation, opacity) = confirmation_frame(phase);
                let icon = if show_confirmation {
                    confirming
                } else {
                    self.icon
                };
                if opacity == 1.0 {
                    icon
                } else {
                    let scale = 0.6 + 0.4 * opacity;
                    icon.transform(Transformation::scale(size(scale, scale)).with_alpha(opacity))
                }
            }
            None if press_scale != 1. => self
                .icon
                .transform(Transformation::scale(size(press_scale, press_scale))),
            None => self.icon,
        };
        button = button.icon(icon);
        button = match self.variant {
            IconButtonVariant::Ghost => button.ghost(),
            IconButtonVariant::Outline => button.outline(),
        };
        button = match &self.shortcut {
            Some(action) => button.tooltip_with_action(self.label, &**action, None),
            None => button.tooltip(self.label),
        };
        match (self.on_click, confirmation) {
            (Some(handler), Some(state)) => button.on_click(move |event, window, cx| {
                handler(event, window, cx);
                if *state.read(cx) {
                    return;
                }
                let hold = if window.is_window_active() && !cx.reduce_motion() {
                    hold + fast
                } else {
                    hold
                };
                state.update(cx, |confirmed, cx| {
                    *confirmed = true;
                    cx.notify();
                });
                let state = state.downgrade();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(hold).await;
                    if let Some(state) = state.upgrade() {
                        state.update(cx, |confirmed, cx| {
                            *confirmed = false;
                            cx.notify();
                        });
                    }
                })
                .detach();
            }),
            (Some(handler), None) => {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            }
            (None, _) => button,
        }
    }
}

fn confirmation_frame(phase: f32) -> (bool, f32) {
    let visibility = phase.clamp(0., 1.) * 2. - 1.;
    (visibility >= 0., visibility.abs())
}

#[cfg(test)]
mod tests {
    use super::confirmation_frame;

    #[test]
    fn confirmation_swaps_icons_at_zero_opacity() {
        assert_eq!(confirmation_frame(0.), (false, 1.));
        assert_eq!(confirmation_frame(0.25), (false, 0.5));
        assert_eq!(confirmation_frame(0.5), (true, 0.));
        assert_eq!(confirmation_frame(0.75), (true, 0.5));
        assert_eq!(confirmation_frame(1.), (true, 1.));
    }
}
