use std::rc::Rc;

use app::AppHandle;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::Size as ComponentSize;
use gpui_kit::prelude::FluentBuilder;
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
use crate::design::{
    Celebration, CelebrationGate, FIRST_GENERATION, StatusBadge, StatusTone, Surface,
    SurfaceVariant, action_button, typography,
};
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
        content = content.child(caption_label(cx, key));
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

fn caption_label(cx: &App, key: &'static str) -> AnyElement {
    local_text(TypographyRole::Caption, cx)
        .child(t!(key))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationOutput {
    Text,
    Image,
    Video,
    Audio,
}

impl GenerationOutput {
    pub fn from_tag_name(tag_name: &str) -> Self {
        match tag_name {
            "text-gen" => Self::Text,
            "image-gen" => Self::Image,
            "video-gen" => Self::Video,
            "audio-gen" => Self::Audio,
            _ => Self::Text,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Text => "node.generation.type.text",
            Self::Image => "node.generation.type.image",
            Self::Video => "node.generation.type.video",
            Self::Audio => "node.generation.type.audio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationCardState {
    MissingOutput,
    Preparing,
    Invalid,
    Unverified,
    Ready,
    Stale,
    Locked,
    Running,
    AwaitingChoice,
    Failed,
    Cancelled,
}

impl GenerationCardState {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::MissingOutput => "node.generation.state.empty",
            Self::Preparing => "node.generation.state.preparing",
            Self::Invalid => "node.generation.state.invalid",
            Self::Unverified => "node.generation.state.unverified",
            Self::Ready => "node.generation.state.ready",
            Self::Stale => "node.generation.state.stale",
            Self::Locked => "node.generation.state.locked",
            Self::Running => "node.generation.state.running",
            Self::AwaitingChoice => "node.generation.state.awaiting_choice",
            Self::Failed => "node.generation.state.failed",
            Self::Cancelled => "node.generation.state.cancelled",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::MissingOutput | Self::Cancelled => StatusTone::Neutral,
            Self::Preparing | Self::Running => StatusTone::Running,
            Self::Invalid | Self::Failed => StatusTone::Danger,
            Self::Unverified | Self::Stale | Self::Locked | Self::AwaitingChoice => {
                StatusTone::Warning
            }
            Self::Ready => StatusTone::Success,
        }
    }

    pub fn shows_placeholder(self) -> bool {
        match self {
            Self::MissingOutput
            | Self::Preparing
            | Self::Invalid
            | Self::Failed
            | Self::Cancelled => true,
            Self::Unverified
            | Self::Ready
            | Self::Stale
            | Self::Locked
            | Self::Running
            | Self::AwaitingChoice => false,
        }
    }

    pub fn run_disabled(self) -> bool {
        match self {
            Self::Running | Self::Preparing | Self::Locked | Self::Invalid => true,
            Self::MissingOutput
            | Self::Unverified
            | Self::Ready
            | Self::Stale
            | Self::AwaitingChoice
            | Self::Failed
            | Self::Cancelled => false,
        }
    }

    pub fn reruns(self) -> bool {
        match self {
            Self::MissingOutput => false,
            Self::Preparing
            | Self::Invalid
            | Self::Unverified
            | Self::Ready
            | Self::Stale
            | Self::Locked
            | Self::Running
            | Self::AwaitingChoice
            | Self::Failed
            | Self::Cancelled => true,
        }
    }
}

pub fn semantic_card_state(
    freshness: Option<&app::Freshness>,
    locked: bool,
) -> GenerationCardState {
    if locked {
        return GenerationCardState::Locked;
    }
    match freshness {
        Some(app::Freshness::MissingOutput) | None => GenerationCardState::MissingOutput,
        Some(app::Freshness::PendingFacts) => GenerationCardState::Preparing,
        Some(app::Freshness::Invalid) => GenerationCardState::Invalid,
        Some(app::Freshness::UnverifiedOutput) => GenerationCardState::Unverified,
        Some(app::Freshness::Fresh) => GenerationCardState::Ready,
        Some(app::Freshness::Stale) => GenerationCardState::Stale,
        Some(_) => GenerationCardState::MissingOutput,
    }
}

type CardRunHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct GenerationCard {
    node: app::SymbolId,
    name: SharedString,
    output: GenerationOutput,
    state: GenerationCardState,
    result: Option<AnyElement>,
    excerpt: Option<SharedString>,
    on_run: Option<CardRunHandler>,
}

impl GenerationCard {
    pub fn new(
        node: app::SymbolId,
        name: impl Into<SharedString>,
        output: GenerationOutput,
        state: GenerationCardState,
    ) -> Self {
        Self {
            node,
            name: name.into(),
            output,
            state,
            result: None,
            excerpt: None,
            on_run: None,
        }
    }

    pub fn result(mut self, result: AnyElement) -> Self {
        self.result = Some(result);
        self
    }

    pub fn excerpt(mut self, excerpt: impl Into<SharedString>) -> Self {
        self.excerpt = Some(excerpt.into());
        self
    }

    pub fn on_run(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_run = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for GenerationCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let GenerationCard {
            node,
            name,
            output,
            state,
            result,
            excerpt,
            on_run,
        } = self;
        let state_label = t!(state.label_key()).into_owned();
        let locked = state == GenerationCardState::Locked;
        let run_label = if state.reruns() {
            t!("node.generation.rerun")
        } else {
            t!("node.generation.run")
        };
        v_flex()
            .id(ElementId::Name(
                format!("semantic-generation-card-{}", node.as_str()).into(),
            ))
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Body,
                            size,
                            cx,
                        )
                        .child(name.clone()),
                    )
                    .child(StatusBadge::new(state.tone(), state_label)),
            )
            .child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!(output.label_key())),
            )
            .when_some(result, |card, result| card.child(result))
            .when_none(&excerpt, |card| {
                card.when(state.shows_placeholder(), |card| {
                    card.child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .w_full()
                            .min_w_0()
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("node.generation.placeholder")),
                            ),
                    )
                })
            })
            .when_some(excerpt, |card, excerpt| {
                card.child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .w_full()
                        .min_w_0()
                        .child(
                            typography(div(), TypographyRole::Body, ComponentSize::Small, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(excerpt),
                        ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .when(locked, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.status.warning)
                                .child(t!("node.generation.locked_hint")),
                        )
                    })
                    .child(
                        action_button(
                            SharedString::from(format!(
                                "semantic-generation-run-{}",
                                node.as_str()
                            )),
                            !state.run_disabled(),
                            cx,
                        )
                        .xsmall()
                        .label(run_label)
                        .when_some(on_run, |button, handler| {
                            button.on_click(move |_, window, cx| handler(window, cx))
                        }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .when(matches!(state, GenerationCardState::Stale), |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.status.warning)
                                .child(t!("node.generation.stale_hint")),
                        )
                    })
                    .when(locked, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(t!("node.generation.unlock_hint")),
                        )
                    })
                    .when(matches!(state, GenerationCardState::Invalid), |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.status.danger)
                                .child(t!("node.generation.invalid_hint")),
                        )
                    }),
            )
    }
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
