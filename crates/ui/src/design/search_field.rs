use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Sizable, Size};
use gpui_kit::{
    App, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, Styled as _, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::controls::{
    FieldFrameState, field_control, field_frame, inner_height, trailing_field_padding,
};
use super::icons::{Concept, concept};
use super::scaled;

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

    pub fn placeholder(
        self,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let placeholder = placeholder.into();
        if self.state.read(cx).presentation().placeholder() != &placeholder {
            let state = self.state.downgrade();
            window.defer(cx, move |window, cx| {
                if let Some(state) = state.upgrade() {
                    state.update(cx, |input, cx| {
                        if input.presentation().placeholder() != &placeholder {
                            input.set_placeholder(placeholder, window, cx);
                        }
                    });
                }
            });
        }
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
            Size::Size(height) => height,
            Size::XSmall | Size::Small | Size::Medium | Size::Large => {
                scaled(metrics.input_height, cx)
            }
        };
        let icon_size = scaled(metrics.icon, cx);
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        let has_clear = self.clearable
            && !self.disabled
            && state.read(cx).is_editable()
            && !state.read(cx).value().is_empty();
        let padding_x = scaled(metrics.input_padding_x, cx);
        let trailing_padding = trailing_field_padding(padding_x, has_clear);
        let color = if self.disabled {
            colors.text.muted
        } else {
            colors.text.primary
        };
        let input = Input::new(&state)
            .appearance(false)
            .bordered(false)
            .focus_ring(false)
            .disabled(self.disabled)
            .cleanable(self.clearable)
            .gap(scaled(metrics.gap, cx))
            .role(Role::SearchInput)
            .prefix(
                Icon::new(concept(Concept::Search))
                    .with_size(Size::Size(icon_size))
                    .text_color(colors.text.muted),
            );
        let input = field_control(
            input,
            TypographyRole::Control,
            size,
            Some(inner_height(theme, height)),
            color,
            cx,
        );
        div()
            .w_full()
            .min_w_0()
            .on_action(move |_: &Escape, window, cx| {
                let input = key_state.read(cx);
                if self.disabled
                    || !input.is_editable()
                    || !input.focus_handle(cx).is_focused(window)
                {
                    cx.propagate();
                    return;
                }
                if input.value().is_empty() {
                    window.blur(cx);
                } else {
                    key_state.update(cx, |input, cx| {
                        input.clean(window, cx);
                        cx.emit(InputEvent::Change);
                    });
                }
                cx.stop_propagation();
            })
            .child(
                field_frame(
                    theme,
                    FieldFrameState {
                        focused: !self.disabled && focused,
                        invalid: false,
                        disabled: self.disabled,
                    },
                )
                .h(height)
                .pl(padding_x)
                .pr(trailing_padding)
                .child(input),
            )
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use gpui_kit::{AppContext as _, Context, Render, TestAppContext};

    use super::*;

    struct Search(Entity<InputState>);

    impl Render for Search {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            SearchField::new(&self.0)
        }
    }

    #[gpui_kit::test]
    fn escape_clears_the_query_then_blurs(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let (view, window) = cx.add_window_view(|window, cx| {
            Search(cx.new(|cx| InputState::new(window, cx).default_value("query")))
        });
        window.update(|window, cx| {
            let state = view.read(cx).0.clone();
            SearchField::new(&state).placeholder("Find projects", window, cx);
            window.focus(&state.read(cx).focus_handle(cx), cx);
        });
        window.update(|window, cx| {
            let input = view.read(cx).0.read(cx);
            assert_eq!(input.presentation().placeholder().as_ref(), "Find projects");
            window.draw(cx).clear(cx);
        });
        window.simulate_keystrokes("escape");
        window.update(|window, cx| {
            let input = view.read(cx).0.read(cx);
            assert!(input.value().is_empty());
            assert!(input.focus_handle(cx).is_focused(window));
        });
        window.simulate_keystrokes("escape");
        window.update(|window, cx| {
            let input = view.read(cx).0.read(cx);
            assert!(!input.focus_handle(cx).is_focused(window));
        });
    }
}
