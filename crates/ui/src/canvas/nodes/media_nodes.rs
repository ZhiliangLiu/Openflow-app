use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::projection::{NodeViewModel, ZoomTier};

pub fn render(view: &NodeViewModel, tier: ZoomTier, cx: &mut App) -> AnyElement {
    if tier != ZoomTier::Full {
        return div().into_any_element();
    }
    v_flex()
        .gap_1()
        .child(Label::new(view.title.clone()).text_sm())
        .child(
            Label::new(t!("node.unavailable", module = "media"))
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

pub struct VideoNodeView;

pub struct AudioNodeView;

pub struct FrameAnalysisNodeView;
