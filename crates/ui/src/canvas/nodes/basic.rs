use gpui_kit::base::v_flex;
use gpui_kit::*;
use rust_i18n::t;
use theme::TypographyRole;

use crate::canvas::node_card::local_text;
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
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(summary(view, cx))
        .child(caption(t!("node.empty.upload"), cx))
        .child(caption(t!("node.empty.pick_asset"), cx))
        .into_any_element()
}

fn summary(view: &NodeViewModel, cx: &App) -> AnyElement {
    local_text(TypographyRole::Caption, cx)
        .truncate()
        .child(view.summary.clone())
        .into_any_element()
}

fn caption(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text: SharedString = text.into();
    local_text(TypographyRole::Caption, cx)
        .child(text)
        .into_any_element()
}
