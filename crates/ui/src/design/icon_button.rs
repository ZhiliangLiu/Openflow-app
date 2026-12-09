use std::rc::Rc;

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::{Action, App, ClickEvent, ElementId, IntoElement, RenderOnce, SharedString, Window};
use theme::AppTheme;

use super::action_button;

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
        let size = self.size.unwrap_or(theme.style.default_size);
        let hold = theme.style.motion.confirm_hold;
        let label = self.label.clone();
        let confirming = self.confirming.clone();
        let confirmation = confirming
            .as_ref()
            .map(|_| window.use_keyed_state((self.id.clone(), "confirming"), cx, |_, _| false));
        let confirmed = confirmation.as_ref().is_some_and(|state| *state.read(cx));
        let icon = match (&confirming, confirmed) {
            (Some(confirming), true) => confirming.clone(),
            _ => self.icon.clone(),
        };
        let mut button = action_button(self.id.clone(), !self.disabled, cx)
            .with_size(size)
            .icon(icon)
            .accessibility_label(label.clone())
            .selected(self.selected);
        button = match self.variant {
            IconButtonVariant::Ghost => button.ghost(),
            IconButtonVariant::Outline => button.outline(),
        };
        button = match &self.shortcut {
            Some(action) => button.tooltip_with_action(label, &**action, None),
            None => button.tooltip(label),
        };
        let user = self.on_click;
        match confirmation {
            Some(state) => button.on_click(move |event, window, cx| {
                if let Some(user) = user.as_ref() {
                    user.as_ref()(event, window, cx);
                }
                if *state.read(cx) {
                    return;
                }
                state.update(cx, |confirmed, cx| {
                    *confirmed = true;
                    cx.notify();
                });
                window.refresh();
                let state = state.clone();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(hold).await;
                    state.update(cx, |confirmed, cx| {
                        *confirmed = false;
                        cx.notify();
                    });
                    cx.refresh();
                })
                .detach();
            }),
            None => {
                if let Some(user) = user {
                    button.on_click(move |event, window, cx| user.as_ref()(event, window, cx))
                } else {
                    button
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::IconName;

    use super::IconButton;

    #[test]
    fn confirmation_requires_an_explicit_alternative_icon() {
        let plain = IconButton::new("copy", IconName::Copy, "Copy");
        assert!(plain.confirming.is_none());
        let confirming = plain.confirming(IconName::Check);
        assert!(confirming.confirming.is_some());
    }
}
