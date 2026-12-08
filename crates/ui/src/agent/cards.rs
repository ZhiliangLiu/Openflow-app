use gpui_kit::*;

pub fn render_fallback(_cx: &mut App) -> AnyElement {
    div()
        .p_2()
        .child(gpui_kit::component::label::Label::new(""))
        .into_any_element()
}
