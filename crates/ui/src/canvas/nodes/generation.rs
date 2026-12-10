use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::node_card::{NodeCardAction, NodeCardActionHandler};
use crate::canvas::projection::NodeViewModel;
use crate::design::media::generation::{GenerationFrame, GenerationStatus};
use crate::design::typography;

pub fn body(
    view: &NodeViewModel,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
    actions: Option<NodeCardActionHandler>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let Some(status) = view.generation else {
        return v_flex()
            .w_full()
            .min_w_0()
            .child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(Label::new(t!("node.generation.idle"))),
            )
            .into_any_element();
    };
    let aspect = view
        .media
        .as_ref()
        .and_then(|media| media.aspect)
        .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
        .unwrap_or(1.0);
    let (width, height) = crate::canvas::node_card::image_frame_size(Some(aspect), zoom);
    let frame_id = ElementId::Name(format!("node-generation-{}", view.id.as_str()).into());
    let progress = run_progress(view);
    let retry = retry_handler(view, &actions);
    let mut frame = GenerationFrame::new(frame_id, width / height.max(1.0))
        .status(status)
        .progress(progress)
        .seed(view.revision)
        .ambient(false);
    if let Some(retry) = retry {
        frame = frame.on_retry(move |_, window, cx| retry(window, cx));
    }
    let preparing = matches!(status, GenerationStatus::Running)
        && matches!(
            view.run_state.as_ref(),
            Some(app::NodeRunState::Running { task: None, .. })
        );
    let window_active = window.is_window_active();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .child(frame)
        .when(preparing && window_active, |column| {
            column.child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(Label::new(t!("node.run.preparing"))),
            )
        })
        .into_any_element()
}

fn run_progress(view: &NodeViewModel) -> Option<f32> {
    let Some(app::NodeRunState::Running {
        progress: Some(progress),
        ..
    }) = view.run_state.as_ref()
    else {
        return None;
    };
    let completed = progress.completed()?;
    let total = progress.total()?;
    (total > 0).then(|| (completed as f32 / total as f32).clamp(0.0, 1.0))
}

type RetryHandler = Box<dyn Fn(&mut Window, &mut App)>;

fn retry_handler(
    view: &NodeViewModel,
    actions: &Option<NodeCardActionHandler>,
) -> Option<RetryHandler> {
    let Some(actions) = actions.clone() else {
        return None;
    };
    let node = app::NodeId::parse(view.id.as_str()).ok()?;
    let retry = matches!(
        view.generation,
        Some(GenerationStatus::Failed)
            | Some(GenerationStatus::Cancelled)
            | Some(GenerationStatus::Interrupted)
    );
    retry.then(|| {
        let handler: RetryHandler = Box::new(move |window: &mut Window, cx: &mut App| {
            actions(NodeCardAction::Refresh, &node, window, cx);
        });
        handler
    })
}
