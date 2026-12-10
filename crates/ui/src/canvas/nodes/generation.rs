use app::AppHandle;
use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::node_card::{
    IMAGE_WORLD_WIDTH, image_frame_size_for, local_text, media_world_width,
};
use crate::canvas::node_card::{NodeCardAction, NodeCardActionHandler};
use crate::canvas::projection::NodeViewModel;
use crate::design::media::frame::{MediaFrame, MediaItem, MediaSource};
use crate::design::media::generation::{GenerationFrame, GenerationStatus};
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult};
use crate::design::toast::Toast;
use crate::design::typography;
use crate::design::{Celebration, CelebrationGate, FIRST_GENERATION};
use crate::state::ErrorCenter;

pub(crate) struct GenerationCanvasContext {
    pub(crate) app: AppHandle,
    pub(crate) actions: Option<NodeCardActionHandler>,
    pub(crate) result: Option<MediaFrame>,
    pub(crate) open: Option<MediaItem>,
    pub(crate) aspect: Option<f32>,
}

pub(crate) fn body(
    view: &NodeViewModel,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
    context: GenerationCanvasContext,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let Some(status) = view.generation else {
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap);
        if !view.summary.is_empty() {
            content = content.child(
                local_text(TypographyRole::Caption, cx)
                    .truncate()
                    .child(view.summary.clone()),
            );
        }
        content = content.child(caption_label(
            &theme,
            cx,
            caption_key(view).unwrap_or("node.generation.idle"),
        ));
        return content.into_any_element();
    };
    let aspect = context
        .aspect
        .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
        .unwrap_or(1.0);
    let padding = f32::from(theme.style.space.node_padding);
    let world_width = view
        .media
        .as_ref()
        .map(|media| media_world_width(media, padding))
        .unwrap_or(IMAGE_WORLD_WIDTH);
    let (width, height) = image_frame_size_for(Some(aspect), zoom, world_width);
    let frame_id = ElementId::Name(format!("node-generation-{}", view.id.as_str()).into());
    let mut frame = GenerationFrame::new(frame_id, width / height.max(1.0))
        .status(status)
        .progress(run_progress(view))
        .seed(view.revision)
        .ambient(false);
    if let Some(result) = context.result {
        frame = frame.result(result);
    }
    if let Some(retry) = retry_handler(view, &context.actions) {
        frame = frame.on_retry(move |_, window, cx| retry(window, cx));
    }
    if let Some(task) = cancel_target(view) {
        let app = context.app.clone();
        frame = frame.on_cancel(move |_, _window, cx| {
            cancel_task(&app, &task, cx);
        });
    }
    if let Some(item) = context.open.clone() {
        let app = context.app.clone();
        frame = frame.on_open(move |_, window, cx| {
            open_item(&app, &item, window, cx);
        });
    }
    let mut element = frame.into_any_element();
    if status == GenerationStatus::Succeeded {
        if let Some(glow) = glow_id(view) {
            let _ = CelebrationGate::trigger(glow.clone(), window, cx);
            element = Celebration::glow(glow).child(element).into_any_element();
        }
        element = Celebration::burst(FIRST_GENERATION, point(px(width * 0.5), px(height * 0.5)))
            .child(element)
            .into_any_element();
    }
    let mut content = v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap);
    if !view.summary.is_empty() {
        content = content.child(
            local_text(TypographyRole::Caption, cx)
                .truncate()
                .child(view.summary.clone()),
        );
    }
    content = content.child(element);
    if let Some(key) = caption_key(view) {
        content = content.child(caption_label(&theme, cx, key));
    }
    content.into_any_element()
}

pub(crate) fn glow_id(view: &NodeViewModel) -> Option<ElementId> {
    let media = view.media.as_ref()?;
    let MediaSource::ProjectFile(path) = media.item.source() else {
        return None;
    };
    Some(ElementId::Name(
        format!("generation-glow-{}-{}", view.id.as_str(), path.as_str()).into(),
    ))
}

fn caption_label(theme: &AppTheme, cx: &App, key: &'static str) -> AnyElement {
    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
        .text_color(theme.colors.text.muted)
        .child(Label::new(t!(key)))
        .into_any_element()
}

pub(crate) fn caption_key(view: &NodeViewModel) -> Option<&'static str> {
    match view.run_state.as_ref() {
        Some(app::NodeRunState::Blocked) => Some("node.run.blocked"),
        Some(app::NodeRunState::Skipped) => Some("node.run.skipped"),
        Some(app::NodeRunState::Running { task: None, .. }) => Some("node.run.preparing"),
        Some(app::NodeRunState::ResultUnknown { .. }) => Some("node.run.result_unknown_next"),
        _ => None,
    }
}

pub(crate) fn cancel_target(view: &NodeViewModel) -> Option<app::TaskId> {
    match view.run_state.as_ref() {
        Some(app::NodeRunState::Running {
            task: Some(task), ..
        }) => Some(task.clone()),
        _ => None,
    }
}

fn cancel_task(app: &AppHandle, task: &app::TaskId, cx: &mut App) {
    let cancellable = app.task(task).is_some_and(|snapshot| {
        !snapshot.cancellation_requested()
            && matches!(
                snapshot.state(),
                app::TaskState::Queued | app::TaskState::Running
            )
    });
    if !cancellable {
        return;
    }
    if let Err(error) = app.cancel(task) {
        ErrorCenter::report("canvas.generation", error, cx);
    }
}

fn open_item(app: &AppHandle, item: &MediaItem, window: &mut Window, cx: &mut App) {
    let result = MediaViewer::open(app.clone(), vec![item.clone()], 0, None, window, cx);
    if result == ViewerOpenResult::HostUnavailable {
        Toast::error(t!("node.generation.viewer_unavailable").into_owned()).push(window, cx);
    }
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
    let actions = actions.clone()?;
    let node = app::NodeId::parse(view.id.as_str()).ok()?;
    let retry = matches!(
        view.generation,
        Some(
            GenerationStatus::Succeeded
                | GenerationStatus::Failed
                | GenerationStatus::Cancelled
                | GenerationStatus::Interrupted
        )
    );
    retry.then(|| {
        let handler: RetryHandler = Box::new(move |window: &mut Window, cx: &mut App| {
            actions(NodeCardAction::Refresh, &node, window, cx);
        });
        handler
    })
}

#[cfg(test)]
mod tests {
    use super::{cancel_target, caption_key, run_progress};
    use crate::canvas::projection::NodeViewModel;
    use crate::design::media::generation::GenerationStatus;
    use app::{AppError, ErrorCode, NodeRunState, TaskId, TaskProgress};
    use theme::Category;

    use crate::design::status::StatusTone;

    fn view(state: Option<NodeRunState>) -> NodeViewModel {
        NodeViewModel {
            id: app::NodeId::parse("node").expect("node"),
            node_type: "remote-imageGenerationNode".into(),
            title: "node".into(),
            summary: "summary".into(),
            detail_meta: None,
            run_state: state,
            quote_label: None,
            category: Category::Image,
            status: StatusTone::Neutral,
            generation: None,
            media: None,
            revision: 1,
            running: false,
            deletable: true,
            title_is_default: false,
        }
    }

    fn task() -> TaskId {
        TaskId::new()
    }

    fn progress(completed: u64, total: u64) -> TaskProgress {
        TaskProgress::new(TaskId::new())
            .with_completed(completed)
            .with_total(total)
    }

    #[test]
    fn generation_frame_maps_idle_and_each_live_state() {
        assert_eq!(caption_key(&view(None)), None);
        assert_eq!(caption_key(&view(Some(NodeRunState::Waiting))), None);
        assert_eq!(
            caption_key(&view(Some(NodeRunState::Running {
                task: None,
                progress: None
            }))),
            Some("node.run.preparing")
        );
        assert_eq!(
            caption_key(&view(Some(NodeRunState::Skipped))),
            Some("node.run.skipped")
        );
        assert_eq!(
            caption_key(&view(Some(NodeRunState::Blocked))),
            Some("node.run.blocked")
        );
        assert_eq!(
            caption_key(&view(Some(NodeRunState::ResultUnknown {
                task: task(),
                error: AppError::new(ErrorCode::from_static("test.error"))
            }))),
            Some("node.run.result_unknown_next")
        );
        let running = task();
        assert_eq!(
            cancel_target(&view(Some(NodeRunState::Running {
                task: Some(running.clone()),
                progress: None
            }))),
            Some(running)
        );
        assert_eq!(
            cancel_target(&view(Some(NodeRunState::Running {
                task: None,
                progress: None
            }))),
            None
        );
        let mut ran = view(Some(NodeRunState::Running {
            task: Some(task()),
            progress: Some(progress(3, 4)),
        }));
        ran.generation = Some(GenerationStatus::Running);
        assert_eq!(run_progress(&ran), Some(0.75));
        ran.run_state = Some(NodeRunState::Running {
            task: Some(task()),
            progress: Some(progress(1, 0)),
        });
        assert_eq!(run_progress(&ran), None);
    }
}
