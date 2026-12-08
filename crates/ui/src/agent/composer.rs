use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

pub struct Composer {
    input: Entity<InputState>,
}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        Self { input }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }
}

impl Render for Composer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = cx;
        h_flex()
            .p_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(Input::new(&self.input))
    }
}
