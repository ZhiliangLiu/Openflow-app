use std::path::PathBuf;
use std::time::Duration;

use app::playback::PlaybackStatus;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, Size as ControlSize};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::AppDialogWindowExt as _;
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::media::playback::{
    PlaybackOrigin, PlaybackSource, resolve_source_path, stop_current,
};
use crate::design::media::video::VideoPlayer;
use crate::design::{
    AppDialog, DialogActions, DialogSize, EmptyState, EmptyStateVariant, InlineAlert,
    SelectTrigger, StatusTone, action_button, action_button_sized, check_menu_item, typography,
};
use crate::state::AppState;

const THUMBNAIL_BUDGET: usize = 33_554_432;
const MEDIA_HEIGHT_RATIO: f32 = 0.4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SeamReviewEvent {
    OpenAssembleFilm,
    LocateNode(app::NodeKey),
    OpenPromptHelp(app::NodeKey),
    RunVlmCheck { prompt: String },
}

fn vlm_check_prompt(
    outgoing: (&app::NodeKey, &str),
    incoming: (&app::NodeKey, &str),
) -> String {
    let previous = outgoing.0.id().as_str();
    let next = incoming.0.id().as_str();
    let references = [
        format!("{previous}#last"),
        format!("{next}#first"),
        format!("{next}#at=50%"),
        format!("{next}#last"),
    ];
    let mut arguments = serde_json::json!({ "references": references });
    if let app::SymbolScope::Canvas(canvas) = incoming.0.scope() {
        arguments["canvas"] = serde_json::Value::from(canvas.as_str());
    }
    t!(
        "seam_review.vlm_prompt",
        outgoing = outgoing.1,
        incoming = incoming.1,
        arguments = arguments
    )
    .into_owned()
}

pub(crate) fn frame_label(edge: app::SeamEdge, time: Duration) -> String {
    let seconds = format!("{:.2}", time.as_secs_f64());
    match edge {
        app::SeamEdge::First => t!("seam_review.frame.first", seconds = seconds),
        app::SeamEdge::Last => t!("seam_review.frame.last", seconds = seconds),
    }
    .into_owned()
}

enum PaneState {
    NoResult,
    Loading,
    Failed(SharedString),
    Ready {
        time: Duration,
        request: ThumbnailRequest,
        presentation: ThumbnailPresentation,
    },
}

struct SeamPane {
    edge: app::SeamEdge,
    shot: app::SeamShot,
    state: PaneState,
}

impl SeamPane {
    fn new(edge: app::SeamEdge, shot: &app::SeamShot) -> Self {
        Self {
            edge,
            shot: shot.clone(),
            state: if shot.clip().is_some() {
                PaneState::Loading
            } else {
                PaneState::NoResult
            },
        }
    }

    fn key(&self) -> &'static str {
        match self.edge {
            app::SeamEdge::First => "incoming",
            app::SeamEdge::Last => "outgoing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaybackStage {
    Opening,
    Playing,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaybackStep {
    Wait,
    Start,
    NextClip,
    Finish,
}

fn playback_step(
    edge: app::SeamEdge,
    stage: PlaybackStage,
    status: PlaybackStatus,
    position: Duration,
) -> PlaybackStep {
    match (stage, status, edge) {
        (PlaybackStage::Opening, PlaybackStatus::Ready, _) => PlaybackStep::Start,
        (PlaybackStage::Playing, PlaybackStatus::Ended, app::SeamEdge::Last) => {
            PlaybackStep::NextClip
        }
        (PlaybackStage::Playing, PlaybackStatus::Ended, app::SeamEdge::First) => {
            PlaybackStep::Finish
        }
        (PlaybackStage::Playing, PlaybackStatus::Playing, app::SeamEdge::First)
            if position >= app::SEAM_PREVIEW =>
        {
            PlaybackStep::Finish
        }
        _ => PlaybackStep::Wait,
    }
}

#[derive(Clone)]
struct SeamClips {
    outgoing: PathBuf,
    incoming: PathBuf,
    start: Duration,
}

struct SeamPlayback {
    edge: app::SeamEdge,
    stage: PlaybackStage,
    clips: SeamClips,
    player: Entity<VideoPlayer>,
    _observation: Subscription,
}

pub(crate) struct SeamReview {
    app_state: Entity<AppState>,
    node: app::NodeKey,
    loading: bool,
    error: Option<SharedString>,
    seams: Vec<app::VideoSeam>,
    selected: usize,
    panes: Vec<SeamPane>,
    thumbnails: Entity<ThumbnailCache>,
    playback: Option<SeamPlayback>,
    playback_error: bool,
    load_task: Option<Task<()>>,
    frame_job: Option<(app::CancellationToken, Task<()>)>,
    playback_task: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<SeamReviewEvent> for SeamReview {}

impl SeamReview {
    pub(crate) fn new(
        app_state: Entity<AppState>,
        node: app::NodeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, THUMBNAIL_BUDGET, cx));
        let subscriptions = [
            cx.observe(&thumbnails, |review, _, cx| review.sync_presentations(cx)),
            cx.on_release(|review, _| review.cancel_frames()),
        ];
        let mut review = Self {
            app_state,
            node,
            loading: false,
            error: None,
            seams: Vec::new(),
            selected: 0,
            panes: Vec::new(),
            thumbnails,
            playback: None,
            playback_error: false,
            load_task: None,
            frame_job: None,
            playback_task: None,
            _subscriptions: subscriptions,
        };
        review.load(window, cx);
        review
    }

    fn cancel_frames(&mut self) {
        if let Some((cancel, _)) = self.frame_job.take() {
            cancel.cancel();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.load_task = None;
        self.cancel_frames();
        self.stop_playback(cx);
    }

    fn stop_playback(&mut self, cx: &mut Context<Self>) {
        self.playback_task = None;
        self.playback_error = false;
        if let Some(playback) = self.playback.take() {
            playback.player.update(cx, |player, cx| player.close(cx));
        }
        cx.notify();
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        self.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = handle.video_seams(node).await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                review.loading = false;
                match result {
                    Ok(seams) => {
                        review.seams = seams;
                        review.select(0, window, cx);
                    }
                    Err(error) => {
                        review.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam list update dropped");
            }
        }));
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_frames();
        self.stop_playback(cx);
        self.selected = index;
        self.panes = self
            .seams
            .get(index)
            .map(|seam| {
                vec![
                    SeamPane::new(app::SeamEdge::Last, seam.outgoing()),
                    SeamPane::new(app::SeamEdge::First, seam.incoming()),
                ]
            })
            .unwrap_or_default();
        let clips = self
            .panes
            .iter()
            .filter_map(|pane| Some((pane.edge, pane.shot.clip()?.clone())))
            .collect::<Vec<_>>();
        if clips.is_empty() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let cancel = app::CancellationToken::new();
        let job_cancel = cancel.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            for (edge, clip) in clips {
                let result = handle
                    .video_edge_frame(clip, edge, job_cancel.clone())
                    .await;
                if let Err(error) = this.update_in(cx, |review, window, cx| {
                    review.apply_frame(edge, result, window, cx);
                }) {
                    logging::debug!(reason = ?error, "seam frame update dropped");
                    return;
                }
            }
        });
        self.frame_job = Some((cancel, task));
    }

    fn apply_frame(
        &mut self,
        edge: app::SeamEdge,
        result: Result<app::SeamFrame, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.iter_mut().find(|pane| pane.edge == edge) else {
            return;
        };
        pane.state = match result {
            Ok(frame) => {
                let viewport = window.viewport_size();
                let request = ThumbnailRequest::new(
                    MediaItem::new(
                        SharedString::from(format!("seam-frame-{}", pane.key())),
                        pane.shot.title().to_owned(),
                        app::AssetType::Image,
                        MediaSource::Encoded(frame.image().clone()),
                    ),
                    Size {
                        width: viewport.width / 2.,
                        height: viewport.height * MEDIA_HEIGHT_RATIO,
                    },
                    window.scale_factor(),
                    MediaFit::Contain,
                    DecodeTier::Viewer,
                );
                PaneState::Ready {
                    time: frame.time(),
                    presentation: self.thumbnails.read(cx).presentation(&request),
                    request,
                }
            }
            Err(error) => {
                PaneState::Failed(crate::i18n::localize_error(&error).message.into())
            }
        };
        let requests = self
            .panes
            .iter()
            .filter_map(|pane| match &pane.state {
                PaneState::Ready { request, .. } => Some(request.clone()),
                PaneState::NoResult | PaneState::Loading | PaneState::Failed(_) => None,
            })
            .collect();
        self.thumbnails.update(cx, |cache, cx| {
            cache.replace_interest(requests, Vec::new(), window, cx);
        });
        cx.notify();
    }

    fn sync_presentations(&mut self, cx: &mut Context<Self>) {
        let cache = self.thumbnails.read(cx);
        for pane in &mut self.panes {
            if let PaneState::Ready {
                request,
                presentation,
                ..
            } = &mut pane.state
            {
                *presentation = cache.presentation(request);
            }
        }
        cx.notify();
    }

    fn preview_inputs(&self) -> Option<(app::WorkspacePath, app::WorkspacePath, Duration)> {
        let [outgoing, incoming] = self.panes.as_slice() else {
            return None;
        };
        let PaneState::Ready { time, .. } = &outgoing.state else {
            return None;
        };
        Some((
            outgoing.shot.clip()?.clone(),
            incoming.shot.clip()?.clone(),
            time.saturating_sub(app::SEAM_PREVIEW),
        ))
    }

    fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((outgoing, incoming, start)) = self.preview_inputs() else {
            return;
        };
        self.stop_playback(cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.playback_task = Some(cx.spawn_in(window, async move |this, cx| {
            let outgoing =
                resolve_source_path(Some(&handle), &MediaSource::ProjectFile(outgoing)).await;
            let incoming =
                resolve_source_path(Some(&handle), &MediaSource::ProjectFile(incoming)).await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                match outgoing.zip(incoming) {
                    Some((outgoing, incoming)) => review.start_clip(
                        app::SeamEdge::Last,
                        SeamClips {
                            outgoing,
                            incoming,
                            start,
                        },
                        window,
                        cx,
                    ),
                    None => review.playback_error = true,
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam playback update dropped");
            }
        }));
    }

    fn start_clip(
        &mut self,
        edge: app::SeamEdge,
        clips: SeamClips,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.iter().find(|pane| pane.edge == edge) else {
            return;
        };
        let path = match edge {
            app::SeamEdge::Last => clips.outgoing.clone(),
            app::SeamEdge::First => clips.incoming.clone(),
        };
        let source = PlaybackSource::new(path)
            .label(pane.shot.title().to_owned())
            .origin(PlaybackOrigin::Viewer);
        let id = SharedString::from(format!("seam-player-{}", pane.key()));
        self.playback = None;
        let player = cx.new(|cx| {
            VideoPlayer::new(id, source, window, cx)
                .autoplay_muted(false)
                .loop_(false)
        });
        let observation = cx.observe_in(&player, window, |review, player, window, cx| {
            review.advance_playback(&player, window, cx);
        });
        self.playback = Some(SeamPlayback {
            edge,
            stage: PlaybackStage::Opening,
            clips,
            player,
            _observation: observation,
        });
        cx.notify();
    }

    fn advance_playback(
        &mut self,
        player: &Entity<VideoPlayer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(playback) = self
            .playback
            .as_mut()
            .filter(|playback| playback.player == *player)
        else {
            return;
        };
        let (status, position) = {
            let snapshot = player.read(cx).snapshot();
            (snapshot.status, snapshot.position)
        };
        match playback_step(playback.edge, playback.stage, status, position) {
            PlaybackStep::Wait => {}
            PlaybackStep::Start => {
                playback.stage = PlaybackStage::Playing;
                let start =
                    (playback.edge == app::SeamEdge::Last).then_some(playback.clips.start);
                player.update(cx, |player, cx| {
                    if let Some(start) = start {
                        player.seek(start, cx);
                    }
                    player.toggle_transport(cx);
                });
            }
            PlaybackStep::NextClip => {
                let clips = playback.clips.clone();
                self.start_clip(app::SeamEdge::First, clips, window, cx);
            }
            PlaybackStep::Finish => {
                playback.stage = PlaybackStage::Finished;
                if status == PlaybackStatus::Playing {
                    player.update(cx, |player, cx| player.toggle_transport(cx));
                }
                cx.notify();
            }
        }
    }

    fn seam_label(seam: &app::VideoSeam) -> String {
        t!(
            "seam_review.pair",
            outgoing = seam.outgoing().title(),
            incoming = seam.incoming().title()
        )
        .into_owned()
    }

    fn render_header(&self, seam: &app::VideoSeam, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let (join, detail) = match seam.join() {
            app::SeamJoin::Continue => (
                t!("seam_review.join.continue"),
                t!("seam_review.join.continue_detail"),
            ),
            _ => (t!("seam_review.join.cut"), t!("seam_review.join.cut_detail")),
        };
        let picker = (self.seams.len() > 1).then(|| {
            let review = cx.weak_entity();
            let labels = self.seams.iter().map(Self::seam_label).collect::<Vec<_>>();
            let selected = self.selected;
            SelectTrigger::new("seam-review-picker")
                .label(Self::seam_label(seam))
                .accessibility_label(t!("seam_review.picker"))
                .max_w_full()
                .dropdown_menu(move |menu, _, cx| {
                    labels
                        .iter()
                        .cloned()
                        .enumerate()
                        .fold(menu, |menu, (index, label)| {
                            let review = review.clone();
                            menu.item(
                                check_menu_item(label, index == selected, None, cx).on_click(
                                    move |_, window, cx| {
                                        if let Some(review) = review.upgrade() {
                                            review.update(cx, |review, cx| {
                                                review.select(index, window, cx);
                                            });
                                        }
                                    },
                                ),
                            )
                        })
                })
        });
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .children(picker)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(ControlSize::XSmall)
                            .child(SharedString::from(join.into_owned())),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(detail.into_owned())),
                    ),
            )
            .into_any_element()
    }

    fn render_frame(pane: &SeamPane) -> AnyElement {
        let id = SharedString::from(format!("seam-review-frame-{}", pane.key()));
        let frame = match &pane.state {
            PaneState::Ready {
                request,
                presentation,
                ..
            } => MediaFrame::new(id, request.item.source().clone())
                .presentation(presentation.clone()),
            PaneState::NoResult | PaneState::Loading | PaneState::Failed(_) => {
                let state = match pane.state {
                    PaneState::Failed(_) => MediaState::Broken,
                    PaneState::Loading => MediaState::Loading,
                    PaneState::NoResult | PaneState::Ready { .. } => MediaState::PosterUnavailable,
                };
                MediaFrame::new(id, MediaSource::Placeholder(state))
                    .asset_type(app::AssetType::Video)
                    .show_state_copy(false)
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(frame.fit(MediaFit::Contain).fill_container())
            .into_any_element()
    }

    fn render_caption(&self, pane: &SeamPane, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let (side, locate) = match pane.edge {
            app::SeamEdge::Last => (
                t!("seam_review.outgoing"),
                t!("seam_review.locate_outgoing"),
            ),
            app::SeamEdge::First => (
                t!("seam_review.incoming"),
                t!("seam_review.locate_incoming"),
            ),
        };
        let detail: SharedString = match &pane.state {
            PaneState::NoResult => t!("seam_review.no_result").into_owned().into(),
            PaneState::Loading => t!("seam_review.reading_frame").into_owned().into(),
            PaneState::Failed(message) => message.clone(),
            PaneState::Ready { time, .. } => SharedString::from(frame_label(pane.edge, *time)),
        };
        let failed = matches!(pane.state, PaneState::Failed(_));
        let selected = self.selected;
        let node = pane.shot.node().clone();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(side.into_owned())),
            )
            .child(
                typography(
                    div().truncate(),
                    TypographyRole::Body,
                    theme.style.default_size,
                    cx,
                )
                .child(SharedString::from(pane.shot.title().to_owned())),
            )
            .child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(if failed {
                        theme.colors.status.danger
                    } else {
                        theme.colors.text.secondary
                    })
                    .child(detail),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .child(
                        action_button_sized(
                            SharedString::from(format!("seam-review-locate-{}", pane.key())),
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .icon(Icon::new(concept(Concept::Focus)))
                        .label(locate)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SeamReviewEvent::LocateNode(node.clone()));
                        })),
                    )
                    .when(failed, |actions| {
                        actions.child(
                            action_button_sized(
                                SharedString::from(format!("seam-review-retry-{}", pane.key())),
                                true,
                                ControlSize::Small,
                                cx,
                            )
                            .ghost()
                            .label(t!("seam_review.retry"))
                            .on_click(cx.listener(move |review, _, window, cx| {
                                review.select(selected, window, cx);
                            })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_actions(&self, seam: &app::VideoSeam, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let can_play = self.preview_inputs().is_some();
        let missing = self.panes.iter().any(|pane| pane.shot.clip().is_none());
        let mut play = action_button("seam-review-play", can_play, cx)
            .icon(Icon::new(concept(Concept::Run)))
            .label(if self.playback.is_some() {
                t!("seam_review.play_again")
            } else {
                t!("seam_review.play")
            })
            .on_click(cx.listener(|review, _, window, cx| review.play(window, cx)));
        if !can_play {
            play = play.tooltip(if missing {
                t!("seam_review.play_needs_results")
            } else {
                t!("seam_review.play_needs_frame")
            });
        }
        let mut check = action_button("seam-review-vlm-check", !missing, cx)
            .ghost()
            .label(t!("seam_review.vlm_check"))
            .on_click(cx.listener(|review, _, _, cx| {
                if let Some(seam) = review.seams.get(review.selected) {
                    let (outgoing, incoming) = (seam.outgoing(), seam.incoming());
                    cx.emit(SeamReviewEvent::RunVlmCheck {
                        prompt: vlm_check_prompt(
                            (outgoing.node(), outgoing.title()),
                            (incoming.node(), incoming.title()),
                        ),
                    });
                }
            }));
        if missing {
            check = check.tooltip(t!("seam_review.vlm_check_needs_results"));
        }
        let incoming = seam.incoming().node().clone();
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap(theme.style.space.control_gap)
            .child(play)
            .when(self.playback.is_some(), |actions| {
                actions.child(
                    action_button("seam-review-frames", true, cx)
                        .ghost()
                        .label(t!("seam_review.show_frames"))
                        .on_click(cx.listener(|review, _, _, cx| review.stop_playback(cx))),
                )
            })
            .child(check)
            .child(
                action_button("seam-review-assemble-film", true, cx)
                    .ghost()
                    .label(t!("seam_review.open_assemble_film"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(SeamReviewEvent::OpenAssembleFilm);
                    })),
            )
            .child(
                action_button("seam-review-prompt-help", true, cx)
                    .ghost()
                    .label(t!("seam_review.open_prompt_help"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SeamReviewEvent::OpenPromptHelp(incoming.clone()));
                    })),
            )
            .into_any_element()
    }
}

impl Render for SeamReview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let body = v_flex()
            .id("seam-review-body")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap);
        if let Some(error) = &self.error {
            return body.child(
                InlineAlert::new("seam-review-error", t!("seam_review.load_failed"))
                    .tone(StatusTone::Danger)
                    .detail(error.clone())
                    .action(
                        action_button_sized(
                            "seam-review-reload",
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .label(t!("seam_review.retry"))
                        .on_click(cx.listener(|review, _, window, cx| review.load(window, cx))),
                    ),
            );
        }
        if self.loading {
            return body.child(
                typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(t!("seam_review.loading").into_owned())),
            );
        }
        let Some(seam) = self.seams.get(self.selected) else {
            return body.child(
                EmptyState::new(
                    "seam-review-empty",
                    Icon::new(concept(Concept::Compare)),
                    t!("seam_review.empty_title"),
                )
                .variant(EmptyStateVariant::Compact)
                .description(t!("seam_review.empty_detail")),
            );
        };
        let height = window.viewport_size().height * MEDIA_HEIGHT_RATIO;
        let media = match &self.playback {
            Some(playback) => div()
                .w_full()
                .h(height)
                .child(playback.player.clone())
                .into_any_element(),
            None => h_flex()
                .w_full()
                .h(height)
                .gap(theme.style.space.section_gap)
                .children(self.panes.iter().map(Self::render_frame))
                .into_any_element(),
        };
        let header = self.render_header(seam, cx);
        let captions = self
            .panes
            .iter()
            .map(|pane| self.render_caption(pane, cx))
            .collect::<Vec<_>>();
        let actions = self.render_actions(seam, cx);
        body.child(header)
            .child(media)
            .when(self.playback_error, |body| {
                body.child(
                    InlineAlert::new(
                        "seam-review-playback-error",
                        t!("seam_review.playback_failed"),
                    )
                    .tone(StatusTone::Danger),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(theme.style.space.section_gap)
                    .children(captions),
            )
            .child(actions)
    }
}

pub(crate) fn open_seam_review_dialog(
    review: Entity<SeamReview>,
    window: &mut Window,
    cx: &mut App,
) {
    stop_current(cx);
    window.open_app_dialog(cx, move |window, cx| {
        let margin = cx.global::<AppTheme>().style.layout.overlay_edge_margin;
        let closing = review.clone();
        AppDialog::new("seam-review")
            .size(DialogSize::Preview)
            .title(t!("seam_review.title"))
            .actions(DialogActions::new().cancel(t!("shell.action.close")))
            .max_h(window.viewport_size().height - margin * 2.)
            .child(review.clone())
            .on_close(move |_, cx| closing.update(cx, |review, cx| review.close(cx)))
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use app::SeamEdge;
    use app::playback::PlaybackStatus;

    use super::{PlaybackStage, PlaybackStep, playback_step, vlm_check_prompt};
    use crate::i18n::{LocalePreference, scope_locale};

    #[test]
    fn vlm_check_names_the_seam_frames_and_stays_read_only() {
        let canvas = app::SymbolId::parse("ep01").expect("canvas");
        let node = |id: &str| {
            app::NodeKey::new(
                app::SymbolScope::Canvas(canvas.clone()),
                app::SymbolId::parse(id).expect("node"),
            )
        };
        for (locale, read_only) in [
            (LocalePreference::En, "do not edit files"),
            (LocalePreference::ZhCn, "不要修改文件"),
        ] {
            let _locale = scope_locale(locale, None);
            let prompt = vlm_check_prompt((&node("shot01"), "Rain"), (&node("shot02"), "Door"));
            for expected in [
                r##"["shot01#last","shot02#first","shot02#at=50%","shot02#last"]"##,
                r#""canvas":"ep01""#,
                "Rain",
                "Door",
                "visual-review",
                "crop",
                "Uncertain",
                read_only,
            ] {
                assert!(prompt.contains(expected), "{expected} missing in {prompt}");
            }
            assert!(!prompt.contains("%{"));
        }
    }

    #[test]
    fn preview_plays_the_outgoing_tail_then_one_second_of_the_incoming_clip() {
        let step = |edge, stage, status, milliseconds| {
            playback_step(edge, stage, status, Duration::from_millis(milliseconds))
        };
        for edge in [SeamEdge::Last, SeamEdge::First] {
            assert_eq!(
                step(edge, PlaybackStage::Opening, PlaybackStatus::Loading, 0),
                PlaybackStep::Wait
            );
            assert_eq!(
                step(edge, PlaybackStage::Opening, PlaybackStatus::Ready, 0),
                PlaybackStep::Start
            );
            assert_eq!(
                step(edge, PlaybackStage::Playing, PlaybackStatus::Error, 0),
                PlaybackStep::Wait
            );
        }
        for (edge, status, milliseconds, expected) in [
            (SeamEdge::Last, PlaybackStatus::Playing, 4_500, PlaybackStep::Wait),
            (SeamEdge::Last, PlaybackStatus::Ended, 5_000, PlaybackStep::NextClip),
            (SeamEdge::First, PlaybackStatus::Playing, 900, PlaybackStep::Wait),
            (SeamEdge::First, PlaybackStatus::Playing, 1_000, PlaybackStep::Finish),
            (SeamEdge::First, PlaybackStatus::Ended, 600, PlaybackStep::Finish),
        ] {
            assert_eq!(
                step(edge, PlaybackStage::Playing, status, milliseconds),
                expected
            );
        }
        assert_eq!(
            step(
                SeamEdge::First,
                PlaybackStage::Finished,
                PlaybackStatus::Playing,
                2_000
            ),
            PlaybackStep::Wait
        );
    }
}
