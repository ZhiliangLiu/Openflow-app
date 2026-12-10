use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;
use theme::AppTheme;

use crate::canvas::projection::NodeViewModel;

pub fn body(view: &NodeViewModel, cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(summary(view, cx))
        .into_any_element()
}

pub fn image_placeholder(view: &NodeViewModel, cx: &App) -> AnyElement {
    let muted = cx.global::<AppTheme>().colors.text.muted;
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(summary(view, cx))
        .child(Label::new(t!("node.empty.upload")).text_xs().text_color(muted))
        .child(
            Label::new(t!("node.empty.pick_asset"))
                .text_xs()
                .text_color(muted),
        )
        .into_any_element()
}

fn summary(view: &NodeViewModel, cx: &App) -> AnyElement {
    let muted = cx.global::<AppTheme>().colors.text.muted;
    Label::new(view.summary.clone())
        .text_sm()
        .text_color(muted)
        .truncate()
        .into_any_element()
}
