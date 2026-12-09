use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Styled as _, Window,
};
use theme::AppTheme;

use super::scaled;

const SEARCH_ICON_PATH: &str = "icons/search.svg";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscapeAction {
    Clear,
    Blur,
}

fn escape_action(value_is_empty: bool) -> EscapeAction {
    if value_is_empty {
        EscapeAction::Blur
    } else {
        EscapeAction::Clear
    }
}

#[derive(IntoElement)]
pub struct SearchField {
    state: Entity<InputState>,
    size: Option<Size>,
    disabled: bool,
    clearable: bool,
}

impl SearchField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            size: None,
            disabled: false,
            clearable: true,
        }
    }

    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }
}

impl Sizable for SearchField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for SearchField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for SearchField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let colors = &theme.colors;
        let state = self.state.clone();
        let key_state = state.clone();
        let height = match size {
            Size::Size(_) => None,
            Size::XSmall | Size::Small | Size::Medium | Size::Large => {
                Some(scaled(metrics.input_height, cx))
            }
        };
        let icon_size = scaled(metrics.icon, cx);
        div()
            .w_full()
            .min_w_0()
            .on_key_down(move |event, window: &mut Window, cx: &mut App| {
                if event.keystroke.key != "escape" {
                    return;
                }
                match escape_action(key_state.read(cx).value().is_empty()) {
                    EscapeAction::Clear => {
                        key_state.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                            cx.emit(InputEvent::Change);
                        });
                    }
                    EscapeAction::Blur => window.blur(cx),
                }
                cx.stop_propagation();
            })
            .child(
                Input::new(&state)
                    .with_size(size)
                    .when_some(height, |input, height| input.h(height))
                    .disabled(self.disabled)
                    .cleanable(self.clearable)
                    .prefix(
                        Icon::default()
                            .path(SEARCH_ICON_PATH)
                            .with_size(Size::Size(icon_size))
                            .text_color(colors.text.muted),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{escape_action, EscapeAction};

    #[test]
    fn escape_clears_before_it_blurs() {
        assert_eq!(escape_action(false), EscapeAction::Clear);
        assert_eq!(escape_action(true), EscapeAction::Blur);
    }
}
