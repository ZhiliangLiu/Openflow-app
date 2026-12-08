use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

pub struct ProjectSearchPanel;

impl Render for ProjectSearchPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .p_3()
            .child(Label::new(t!("doc.search.title")).text_sm())
            .child(Label::new(t!("doc.search.query_placeholder")).text_xs())
    }
}
