use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size};
use gpui_kit::{
    Action, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, RenderOnce,
    SharedString, Styled as _, Transformation, Window, size,
};
use theme::{AppTheme, FocusRingPlacement};

use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

use super::scaled;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum IconButtonVariant {
    #[default]
    Ghost,
    Outline,
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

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
