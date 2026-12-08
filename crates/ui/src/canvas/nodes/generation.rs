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
        .child(Label::new(view.summary.clone()).text_xs())
        .child(
            Label::new(
                view.quote_label
                    .clone()
                    .unwrap_or_else(|| t!("node.quote.loading").into()),
            )
            .text_xs()
            .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

pub fn trigger_canvas_run(
    canvas: app::CanvasId,
    scope: app::RunScope,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    _cx: &mut gpui_kit::App,
) {
    let handle = app_state.read(_cx).handle().clone();
    match handle.run_canvas(&canvas, scope) {
        Ok(task) => {
            logging::info!(task_id = %task.id(), "canvas run started");
            drop(task);
        }
        Err(error) => logging::warn!(
            error.code = %error.code(),
            error.id = %error.id(),
            "canvas run rejected"
        ),
    }
}
