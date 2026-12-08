use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::projection::{NodeViewModel, ZoomTier};

pub fn render(node_type: &str, view: &NodeViewModel, tier: ZoomTier, cx: &mut App) -> AnyElement {
    if tier != ZoomTier::Full {
        return div().into_any_element();
    }
    if node_type == "canvasGroup" {
        return v_flex()
            .p_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().accent.opacity(0.2))
            .child(Label::new(view.title.clone()).text_sm())
            .into_any_element();
    }
    if node_type.contains("image") {
        return v_flex()
            .gap_1()
            .child(Label::new(t!("node.empty.upload")).text_xs())
            .child(Label::new(t!("node.empty.pick_asset")).text_xs())
            .into_any_element();
    }
    v_flex()
        .gap_1()
        .child(Label::new(view.summary.clone()).text_xs())
        .into_any_element()
}

pub struct TextNodeView;

pub struct ImageNodeView;

pub struct GroupNodeView;
