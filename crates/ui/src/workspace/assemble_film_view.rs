use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use app::playback::PlaybackStatus;
use app::{AssetType, CancellationToken, WorkspacePath};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Selectable as _, Size as ControlSize, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{FilmClip, FilmTimeline, SemanticSnapshot, SymbolId};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{
    MediaFit, MediaFrame, MediaItem, MediaSource, MediaState,
};
use crate::design::media::playback::{PlaybackOrigin, PlaybackSource, resolve_source_path};
use crate::design::media::video::VideoPlayer;
use crate::design::{
    AppMenu, AppMenuItem, CheckboxField, EmptyState, EmptyStateVariant, IconButton, Row,
    ScrollRegion, Surface, SurfaceVariant, action_button, action_button_sized, typography,
};
use crate::format;
use crate::state::{AppState, AppStateEvent};
use crate::workspace::assemble_film::AssembleFilmState;

const ASSEMBLE_THUMBNAIL_WIDTH: Pixels = px(64.);
const ASSEMBLE_MEDIA_ASPECT: f32 = 16.0 / 9.0;
const THUMBNAIL_CACHE_BYTES: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssembleFilmEvent {
    ClosePanel,
    LocateNode(String),
    InsertTitleCardAfter(String),
    RenderNode(String),
    StartRender,
    CancelRender,
}

#[derive(Default)]
struct FilmInterest {
    visible: Vec<ThumbnailRequest>,
    prefetch: Vec<ThumbnailRequest>,
}

#[derive(Clone)]
struct FilmPosters {
    service: Entity<ExtractionService>,
    active: Rc<Cell<bool>>,
}

impl FilmPosters {
    fn replace(&self, videos: &[MediaItem], cx: &mut App) {
        let was_active = self.active.replace(!videos.is_empty());
        if was_active || !videos.is_empty() {
            self.service.update(cx, |service, cx| {
                service.set_active(
                    "assemble-film",
                    videos.iter().map(|item| item.id().clone()).collect(),
                    cx,
                );
                service.request_items(videos, cx);
            });
        }
    }
}

struct FilmFrames {
    project: Option<String>,
    media_revisions: Rc<RefCell<HashMap<String, u64>>>,
    cache: Entity<ThumbnailCache>,
    posters: FilmPosters,
    interest: Rc<RefCell<FilmInterest>>,
    scale: f32,
}

impl FilmFrames {
    fn item(&self, id: SharedString, source: MediaSource, kind: AssetType) -> MediaItem {
        let source = match source {
            MediaSource::ProjectFile(_) if self.project.is_none() => {
                MediaSource::Placeholder(MediaState::Missing)
            }
            source => source,
        };
        let key = match &source {
            MediaSource::ProjectFile(path) => SharedString::from(format!(
                "assemble-film-file-{}-{}",
                self.project.as_deref().unwrap_or_default(),
                path.as_str()
            )),
            _ => id.clone(),
        };
        let revision = match &source {
            MediaSource::ProjectFile(path) => self
                .media_revisions
                .borrow()
                .get(path.as_str())
                .copied()
                .unwrap_or_default(),
            MediaSource::Asset(_)
            | MediaSource::LocalFile(_)
            | MediaSource::Encoded(_)
            | MediaSource::Placeholder(_) => 0,
        };
        MediaItem::new(key, id, kind, source).revision(revision)
    }

    fn frame(
        &self,
        id: SharedString,
        source: MediaSource,
        kind: AssetType,
        fit: MediaFit,
        width: Pixels,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let size = Size {
            width,
            height: width / ASSEMBLE_MEDIA_ASPECT,
        };
        let item = self.item(id.clone(), source.clone(), kind);
        let request = ThumbnailRequest::new(item, size, self.scale, fit, DecodeTier::Thumbnail);
        let presentation = self
            .posters
            .service
            .read(cx)
            .poster(&request.item)
            .as_ref()
            .map(frame_presentation)
            .unwrap_or_else(|| self.cache.read(cx).presentation(&request));
        let interest = self.interest.clone();
        div()
            .relative()
            .w_full()
            .child(
                MediaFrame::new(id, source)
                    .asset_type(kind)
                    .presentation(presentation)
                    .fit(fit)
                    .aspect(Some(ASSEMBLE_MEDIA_ASPECT))
                    .paint_size((width == ASSEMBLE_THUMBNAIL_WIDTH).then_some(size))
                    .filmstrip(width == ASSEMBLE_THUMBNAIL_WIDTH),
            )
            .child(
                canvas(
                    move |bounds, window, _| {
                        let mut viewport = window.content_mask().bounds;
                        let mut request = request;
                        request.frame = bounds.size;
                        request.scale = window.scale_factor();
                        if bounds.intersects(&viewport) {
                            interest.borrow_mut().visible.push(request);
                        } else {
                            viewport.origin.y -= bounds.size.height;
                            viewport.size.height += bounds.size.height * 2.;
                            if bounds.intersects(&viewport) {
                                interest.borrow_mut().prefetch.push(request);
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }

    fn commit(self) -> impl IntoElement {
        canvas(
            move |_, window, cx| {
                let Self {
                    cache,
                    posters,
                    interest,
                    ..
                } = self;
                window.defer(cx, move |window, cx| {
                    let FilmInterest { visible, prefetch } = interest.take();
                    let videos: Vec<_> = visible
                        .iter()
                        .chain(&prefetch)
                        .filter(|request| {
                            request.item.asset_type() == AssetType::Video
                                && matches!(request.item.source(), MediaSource::ProjectFile(_))
                        })
                        .map(|request| request.item.clone())
                        .collect();
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(visible, prefetch, window, cx)
                    });
                    posters.replace(&videos, cx);
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

struct FilmPreview {
    clips: Vec<FilmClip>,
    index: usize,
    window: AnyWindowHandle,
    player: Option<Entity<VideoPlayer>>,
    subscription: Option<Subscription>,
}

pub struct AssembleFilmPanel {
    app_state: Entity<AppState>,
    cache: Entity<ThumbnailCache>,
    posters: FilmPosters,
    state: AssembleFilmState,
    media_revisions: Rc<RefCell<HashMap<String, u64>>>,
    cancel_token: Option<CancellationToken>,
    preview: Option<FilmPreview>,
    preview_generation: u64,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AssembleFilmPanel {
    pub fn new(app_state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let handle = app_state.read(cx).handle().clone();
        let cache = cx.new(|cx| ThumbnailCache::new(handle.clone(), THUMBNAIL_CACHE_BYTES, cx));
        let extractor = ExtractionService::ensure(cx, Some(handle));
        let subscriptions = vec![
            cx.observe(&cache, |_, _, cx| cx.notify()),
            cx.observe(&extractor, |_, _, cx| cx.notify()),
            cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
                if let AppStateEvent::ExternalChange { path, .. } = event {
                    this.media_file_changed(path, cx);
                }
                if let AppStateEvent::ProjectChanged = event {
                    this.media_revisions.borrow_mut().clear();
                    cx.notify();
                }
            }),
        ];
        Self {
            app_state,
            cache,
            posters: FilmPosters {
                service: extractor,
                active: Rc::default(),
            },
            state: AssembleFilmState::new(),
            media_revisions: Rc::new(RefCell::new(HashMap::new())),
            cancel_token: None,
            preview: None,
            preview_generation: 0,
            focus_handle: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        }
    }

    fn media_file_changed(&mut self, path: &WorkspacePath, cx: &mut Context<Self>) {
        let used = self.state.timeline.as_ref().is_some_and(|timeline| {
            timeline
                .clips
                .iter()
                .any(|clip| clip.visual_path == path.as_str())
        });
        if !used {
            return;
        }
        let mut revisions = self.media_revisions.borrow_mut();
        let revision = revisions.entry(path.as_str().to_owned()).or_default();
        *revision = revision.wrapping_add(1);
        drop(revisions);
        cx.notify();
    }

    pub fn state(&self) -> &AssembleFilmState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut AssembleFilmState {
        &mut self.state
    }

    pub fn refresh_timeline(
        &mut self,
        snapshot: &SemanticSnapshot,
        ordered_shots: &[SymbolId],
        cx: &mut Context<Self>,
    ) {
        let previous_selection = self
            .state
            .selected_timeline()
            .map(|timeline| timeline.clips);
        self.state.refresh_timeline(snapshot, ordered_shots);
        let selection = self
            .state
            .selected_timeline()
            .map(|timeline| timeline.clips);
        if previous_selection != selection {
            self.stop_preview(cx);
        }
        let active = self
            .state
            .timeline
            .as_ref()
            .map(|timeline| {
                timeline
                    .clips
                    .iter()
                    .map(|clip| clip.visual_path.clone())
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();
        self.media_revisions
            .borrow_mut()
            .retain(|path, _| active.contains(path));
    }

    pub fn is_open(&self) -> bool {
        self.state.is_open()
    }

    pub fn open_panel(&mut self, cx: &mut Context<Self>) {
        self.state.open = true;
        cx.notify();
    }

    pub fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.stop_preview(cx);
        self.state.open = false;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn begin_render(&mut self, cx: &mut Context<Self>) -> Option<CancellationToken> {
        if self.state.rendering
            || self
                .state
                .selected_timeline()
                .is_none_or(|timeline| timeline.clips.is_empty())
        {
            return None;
        }
        self.stop_preview(cx);
        let cancel = CancellationToken::new();
        self.cancel_token = Some(cancel.clone());
        self.state.rendering = true;
        cx.notify();
        Some(cancel)
    }

    pub fn cancel_render(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.cancel_token {
            cancel.cancel();
        }
        cx.notify();
    }

    pub fn finish_render(&mut self, cx: &mut Context<Self>) {
        self.cancel_token = None;
        self.state.rendering = false;
        cx.notify();
    }

    pub fn set_last_output(&mut self, output: String, cx: &mut Context<Self>) {
        self.state.last_output = Some(output);
        cx.notify();
    }

    pub fn sync_panel_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            if self.preview.is_some() {
                self.stop_preview(cx);
            }
            self.posters.replace(&[], cx);
            self.cache.update(cx, |cache, cx| {
                cache.replace_interest(Vec::new(), Vec::new(), window, cx)
            });
        }
    }

    pub fn reset_project_state(&mut self, cx: &mut Context<Self>) {
        self.stop_preview(cx);
        if let Some(cancel) = self.cancel_token.take() {
            cancel.cancel();
        }
        self.state = AssembleFilmState::new();
        self.media_revisions.borrow_mut().clear();
        self.cache.update(cx, |cache, cx| cache.clear(cx));
        cx.notify();
    }

    fn start_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clips) = self
            .state
            .selected_timeline()
            .map(|timeline| timeline.clips)
            .filter(|clips| !clips.is_empty())
        else {
            return;
        };
        self.stop_preview(cx);
        self.preview = Some(FilmPreview {
            clips,
            index: 0,
            window: window.window_handle(),
            player: None,
            subscription: None,
        });
        self.resolve_preview_clip(0, cx);
        cx.notify();
    }

    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            self.stop_preview(cx);
        } else {
            self.start_preview(window, cx);
        }
    }

    fn stop_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let Some(mut preview) = self.preview.take() else {
            return;
        };
        drop(preview.subscription.take());
        if let Some(player) = preview.player.take() {
            player.update(cx, |player, cx| player.close(cx));
        }
        cx.notify();
    }

    fn set_clip_selected(&mut self, node_id: &str, selected: bool, cx: &mut Context<Self>) {
        if self.state.set_clip_selected(node_id, selected) {
            self.stop_preview(cx);
            cx.notify();
        }
    }

    fn preview_attempt_active(&self, generation: u64, index: usize) -> bool {
        self.preview_generation == generation
            && self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.index == index)
    }

    fn resolve_preview_clip(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(clip) = self
            .preview
            .as_ref()
            .and_then(|preview| preview.clips.get(index))
            .cloned()
        else {
            self.stop_preview(cx);
            return;
        };
        let Some(window_handle) = self.preview.as_ref().map(|preview| preview.window) else {
            return;
        };
        if let Some(preview) = self.preview.as_mut() {
            preview.index = index;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        let app_handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = match WorkspacePath::parse(&clip.visual_path) {
                Ok(path) => {
                    resolve_source_path(Some(&app_handle), &MediaSource::ProjectFile(path)).await
                }
                Err(_) => None,
            };
            let Some(path) = path else {
                let updated = this.update(cx, |panel, cx| {
                    panel.skip_preview_clip(generation, index, cx);
                });
                if let Err(error) = updated {
                    logging::debug!(
                        reason = %error,
                        "assemble film preview skip update dropped"
                    );
                }
                return;
            };
            let active = this
                .read_with(&*cx, |panel, _| {
                    panel.preview_attempt_active(generation, index)
                })
                .unwrap_or(false);
            if !active {
                return;
            }
            let element_id = ElementId::Name(
                format!("assemble-film-preview-player-{}", clip.node_id).into(),
            );
            let player = match window_handle.update(cx, |_, window, cx| {
                let source = PlaybackSource::new(path)
                    .label(clip.title.clone())
                    .origin(PlaybackOrigin::Viewer);
                cx.new(|cx| {
                    VideoPlayer::new(element_id, source, window, cx)
                        .play_on_ready()
                        .loop_(false)
                })
            }) {
                Ok(player) => player,
                Err(error) => {
                    logging::debug!(
                        reason = %error,
                        "assemble film preview window unavailable"
                    );
                    let updated = this.update(cx, |panel, cx| {
                        panel.abort_preview_attempt(generation, index, cx);
                    });
                    if let Err(error) = updated {
                        logging::debug!(
                            reason = %error,
                            "assemble film preview abort update dropped"
                        );
                    }
                    return;
                }
            };
            let updated = this.update(cx, |panel, cx| {
                panel.install_preview_player(generation, index, player, cx);
            });
            if let Err(error) = updated {
                logging::debug!(
                    reason = %error,
                    "assemble film preview install dropped"
                );
            }
        })
        .detach();
    }

    fn abort_preview_attempt(&mut self, generation: u64, index: usize, cx: &mut Context<Self>) {
        if self.preview_attempt_active(generation, index) {
            self.stop_preview(cx);
        }
    }

    fn skip_preview_clip(&mut self, generation: u64, index: usize, cx: &mut Context<Self>) {
        if !self.preview_attempt_active(generation, index) {
            return;
        }
        let next = index + 1;
        let has_next = self
            .preview
            .as_ref()
            .is_some_and(|preview| next < preview.clips.len());
        if has_next {
            self.resolve_preview_clip(next, cx);
        } else {
            self.stop_preview(cx);
        }
    }

    fn install_preview_player(
        &mut self,
        generation: u64,
        index: usize,
        player: Entity<VideoPlayer>,
        cx: &mut Context<Self>,
    ) {
        if !self.preview_attempt_active(generation, index) {
            player.update(cx, |player, cx| player.close(cx));
            return;
        }
        let (previous_player, previous_subscription) = match self.preview.as_mut() {
            Some(preview) => (preview.player.take(), preview.subscription.take()),
            None => {
                player.update(cx, |player, cx| player.close(cx));
                return;
            }
        };
        drop(previous_subscription);
        if let Some(previous_player) = previous_player {
            previous_player.update(cx, |player, cx| player.close(cx));
        }
        let subscription = cx.observe(&player, |this, player, cx| {
            this.preview_player_observed(&player, cx);
        });
        if let Some(preview) = self.preview.as_mut() {
            preview.player = Some(player);
            preview.subscription = Some(subscription);
        }
        cx.notify();
    }

    fn preview_player_observed(&mut self, player: &Entity<VideoPlayer>, cx: &mut Context<Self>) {
        let is_current = self
            .preview
            .as_ref()
            .and_then(|preview| preview.player.as_ref())
            .is_some_and(|current| current.entity_id() == player.entity_id());
        if !is_current {
            return;
        }
        if player.read(cx).snapshot().status != PlaybackStatus::Ended {
            return;
        }
        let next_index = match self.preview.as_ref() {
            Some(preview) if preview.index + 1 < preview.clips.len() => preview.index + 1,
            _ => return,
        };
        let (previous_player, previous_subscription) = match self.preview.as_mut() {
            Some(preview) => (preview.player.take(), preview.subscription.take()),
            None => return,
        };
        drop(previous_subscription);
        if let Some(previous_player) = previous_player {
            previous_player.update(cx, |player, cx| player.close(cx));
            drop(previous_player);
        }
        self.resolve_preview_clip(next_index, cx);
    }

    fn render_header(&self, summary: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        h_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .justify_between()
            .gap(space.control_gap)
            .py(space.control_gap)
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(space.field_detail_gap)
                    .child(typography(
                        div().truncate().child(t!("assemble_film.title").to_string()),
                        TypographyRole::PanelTitle,
                        theme.style.default_size,
                        cx,
                    ))
                    .child(typography(
                        div().truncate().child(summary),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    )),
            )
            .child(
                IconButton::new(
                    "assemble-film-close",
                    concept(Concept::Close),
                    t!("shell.action.close").to_string(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_panel(cx);
                    cx.emit(AssembleFilmEvent::ClosePanel);
                })),
            )
            .into_any_element()
    }

    fn clip_duration(
        &self,
        frames: &FilmFrames,
        clip_id: &str,
        visual_path: &str,
        stored_duration_ms: Option<u64>,
        cx: &App,
    ) -> Option<Duration> {
        let media_id = SharedString::from(format!("assemble-film-media-{clip_id}"));
        let item = frames.item(
            media_id,
            studio_media_source(Some(visual_path)),
            AssetType::Video,
        );
        stored_duration_ms
            .map(duration_from_milliseconds)
            .or_else(|| frames.posters.service.read(cx).duration(&item))
    }

    fn render_clips(
        &self,
        timeline: &FilmTimeline,
        frames: &FilmFrames,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let mut list = v_flex().w_full().gap(space.control_gap);
        for (index, clip) in timeline.clips.iter().enumerate() {
            let selected = self.state.is_clip_selected(&clip.node_id);
            let playing = self.preview.as_ref().is_some_and(|preview| {
                preview
                    .clips
                    .get(preview.index)
                    .is_some_and(|current| current.node_id == clip.node_id)
            });
            let media_source = studio_media_source(Some(&clip.visual_path));
            let media_id = SharedString::from(format!("assemble-film-media-{}", clip.node_id));
            let duration_label = self
                .clip_duration(
                    frames,
                    &clip.node_id,
                    &clip.visual_path,
                    clip.duration_ms,
                    cx,
                )
                .map(format::media_duration)
                .unwrap_or_else(|| t!("assemble_film.duration_unknown").to_string());
            let duration_color = if selected {
                theme.colors.text.primary
            } else {
                theme.colors.text.muted
            };
            let node_id = clip.node_id.clone();
            let check_node_id = clip.node_id.clone();
            let insert_label =
                SharedString::from(t!("assemble_film.action.insert_title_card").into_owned());
            let menu_node_id = clip.node_id.clone();
            let menu_panel = cx.weak_entity();
            let menu_label = insert_label.clone();
            let clip_menu = IconButton::new(
                SharedString::from(format!("assemble-film-clip-menu-{}", clip.node_id)),
                concept(Concept::More),
                t!("assemble_film.clip.more").to_string(),
            )
            .with_size(ControlSize::Small)
            .tooltip(t!("assemble_film.clip.more").to_string())
            .dropdown_menu(move |menu, window, cx| {
                let panel = menu_panel.clone();
                let node_id = menu_node_id.clone();
                let label = menu_label.clone();
                AppMenu::new()
                    .item(
                        AppMenuItem::new(label.clone())
                            .concept(Concept::Add)
                            .accessibility_label(label)
                            .on_select(move |_, _, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |_, cx| {
                                        cx.emit(AssembleFilmEvent::InsertTitleCardAfter(
                                            node_id.clone(),
                                        ));
                                    });
                                }
                            }),
                    )
                    .build_in(menu, window, cx)
            });
            let checkbox = CheckboxField::new(
                SharedString::from(format!("assemble-film-clip-check-{}", clip.node_id)),
                selected,
            )
            .accessibility_label(clip.title.clone())
            .with_size(ControlSize::Small)
            .on_change(cx.listener(move |this, checked, _, cx| {
                this.set_clip_selected(&check_node_id, *checked, cx);
            }));
            let mut row = Row::new(SharedString::from(format!(
                "assemble-film-clip-{}",
                clip.node_id
            )))
            .multiline()
            .label(clip.title.clone())
            .leading(
                h_flex()
                    .items_center()
                    .gap(space.control_gap)
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "assemble-film-clip-check-wrap-{}",
                                clip.node_id
                            )))
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(checkbox),
                    )
                    .child(
                        div()
                            .w(ASSEMBLE_THUMBNAIL_WIDTH)
                            .flex_shrink_0()
                            .when(!selected, |thumbnail| {
                                thumbnail.opacity(theme.style.disabled_opacity())
                            })
                            .child(frames.frame(
                                media_id,
                                media_source,
                                AssetType::Video,
                                MediaFit::Cover,
                                ASSEMBLE_THUMBNAIL_WIDTH,
                                cx,
                            )),
                    ),
            )
            .trailing_actions(clip_menu)
            .trailing(
                typography(
                    div().whitespace_nowrap().child(duration_label),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                )
                .text_color(duration_color),
            )
            .selected(playing)
            .with_size(ControlSize::Small)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(AssembleFilmEvent::LocateNode(node_id.clone()));
            }));
            if !selected {
                row = row.hide_label().child(
                    typography(
                        div().flex_1().min_w_0(),
                        TypographyRole::Control,
                        ControlSize::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(clip.title.clone()),
                );
            }
            let group_id =
                SharedString::from(format!("assemble-film-insert-group-{}", clip.node_id));
            let mut group = v_flex()
                .w_full()
                .min_w_0()
                .group(group_id.clone())
                .child(row);
            if index + 1 < timeline.clips.len() {
                let plus_node_id = clip.node_id.clone();
                let plus = IconButton::new(
                    SharedString::from(format!("assemble-film-insert-after-{}", clip.node_id)),
                    concept(Concept::Add),
                    insert_label.clone(),
                )
                .with_size(ControlSize::Small)
                .tooltip(insert_label)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(AssembleFilmEvent::InsertTitleCardAfter(
                        plus_node_id.clone(),
                    ));
                }));
                group = group.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_center()
                        .py(space.field_detail_gap)
                        .opacity(theme.style.disabled_opacity())
                        .group_hover(group_id, |style| style.opacity(1.))
                        .child(plus),
                );
            }
            list = list.child(group);
        }
        list.into_any_element()
    }

    fn render_preview(&self, cx: &App) -> Option<AnyElement> {
        let preview = self.preview.as_ref()?;
        let clip = preview.clips.get(preview.index)?;
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let caption = t!(
            "assemble_film.preview.position",
            index = preview.index + 1,
            count = preview.clips.len(),
            title = clip.title.clone()
        )
        .to_string();
        Some(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .gap(space.field_detail_gap)
                .pb(space.control_gap)
                .child(
                    div()
                        .w_full()
                        .aspect_ratio(ASSEMBLE_MEDIA_ASPECT)
                        .overflow_hidden()
                        .bg(theme.colors.surface.sunken)
                        .when_some(preview.player.clone(), |area, player| area.child(player)),
                )
                .child(
                    typography(
                        div().w_full().truncate(),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(caption),
                )
                .into_any_element(),
        )
    }

    fn render_missing_video(
        &self,
        timeline: &FilmTimeline,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let mut rows = v_flex().w_full().gap(space.field_detail_gap);
        for shot in &timeline.missing_video {
            let locate_node_id = shot.node_id.clone();
            let render_node_id = shot.node_id.clone();
            rows = rows.child(
                Row::new(SharedString::from(format!(
                    "assemble-film-missing-{}",
                    shot.node_id
                )))
                .label(shot.title.clone())
                .with_size(ControlSize::Small)
                .trailing(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap(space.control_gap)
                        .child(
                            typography(
                                div().whitespace_nowrap(),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(t!("assemble_film.missing.not_rendered")),
                        )
                        .child(
                            action_button_sized(
                                SharedString::from(format!(
                                    "assemble-film-missing-render-{}",
                                    shot.node_id
                                )),
                                true,
                                ControlSize::Small,
                                cx,
                            )
                            .label(t!("assemble_film.action.render").to_string())
                            .primary()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(AssembleFilmEvent::RenderNode(
                                    render_node_id.clone(),
                                ));
                            })),
                        )
                        .child(
                            action_button_sized(
                                SharedString::from(format!(
                                    "assemble-film-locate-{}",
                                    shot.node_id
                                )),
                                true,
                                ControlSize::Small,
                                cx,
                            )
                            .label(t!("assemble_film.locate").to_string())
                            .icon(concept(Concept::Focus))
                            .ghost()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(AssembleFilmEvent::LocateNode(
                                    locate_node_id.clone(),
                                ));
                            })),
                        ),
                ),
            );
        }
        v_flex()
            .w_full()
            .gap(space.control_gap)
            .child(typography(
                div().child(
                    t!(
                        "assemble_film.missing.title",
                        count = timeline.missing_video.len()
                    )
                    .to_string(),
                ),
                TypographyRole::Eyebrow,
                ControlSize::Small,
                cx,
            ))
            .child(rows)
            .into_any_element()
    }
}

fn duration_from_milliseconds(milliseconds: u64) -> Duration {
    Duration::new(
        milliseconds / 1000,
        ((milliseconds % 1000) * 1_000_000) as u32,
    )
}

fn studio_media_source(path: Option<&str>) -> MediaSource {
    path.and_then(|path| {
        let path = WorkspacePath::parse(path).ok()?;
        (!path.as_str().is_empty()).then_some(MediaSource::ProjectFile(path))
    })
    .unwrap_or(MediaSource::Placeholder(MediaState::PosterUnavailable))
}

impl EventEmitter<AssembleFilmEvent> for AssembleFilmPanel {}

impl Render for AssembleFilmPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let frames = FilmFrames {
            cache: self.cache.clone(),
            posters: self.posters.clone(),
            project: self
                .app_state
                .read(cx)
                .project()
                .map(|project| project.directory().to_string_lossy().into_owned()),
            media_revisions: self.media_revisions.clone(),
            interest: Rc::default(),
            scale: window.scale_factor(),
        };
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let border_width = theme.style.border.width;
        let border_color = theme.colors.border.subtle;
        let timeline = self.state.timeline.clone();
        let mut selected_clip_count = 0usize;
        let mut total_duration_ms = 0u64;
        if let Some(timeline) = &timeline {
            for clip in &timeline.clips {
                if !self.state.is_clip_selected(&clip.node_id) {
                    continue;
                }
                selected_clip_count += 1;
                if let Some(duration) = self.clip_duration(
                    &frames,
                    &clip.node_id,
                    &clip.visual_path,
                    clip.duration_ms,
                    cx,
                ) {
                    total_duration_ms =
                        total_duration_ms.saturating_add(duration.as_millis() as u64);
                }
            }
        }
        let summary = t!(
            "assemble_film.summary",
            clips = selected_clip_count,
            duration = format::media_duration(duration_from_milliseconds(total_duration_ms))
        )
        .to_string();
        let has_any_clips = timeline
            .as_ref()
            .is_some_and(|timeline| !timeline.clips.is_empty());
        let has_selection = selected_clip_count > 0;
        let disabled_tooltip = if !has_any_clips {
            Some(t!("assemble_film.disabled.no_clips").to_string())
        } else if !has_selection {
            Some(t!("assemble_film.disabled.no_selection").to_string())
        } else {
            None
        };
        let rendering = self.state.rendering;
        let previewing = self.preview.is_some();
        let preview_area = self.render_preview(cx);

        let body = match &timeline {
            None => EmptyState::new(
                "assemble-film-empty",
                concept(Concept::Video),
                t!("assemble_film.empty.title").to_string(),
            )
            .description(t!("assemble_film.empty.description").to_string())
            .variant(EmptyStateVariant::Inline)
            .into_any_element(),
            Some(timeline) if timeline.clips.is_empty() && timeline.missing_video.is_empty() => {
                EmptyState::new(
                    "assemble-film-empty",
                    concept(Concept::Video),
                    t!("assemble_film.empty.title").to_string(),
                )
                .description(t!("assemble_film.empty.description").to_string())
                .variant(EmptyStateVariant::Inline)
                .into_any_element()
            }
            Some(timeline) => {
                let mut content = v_flex().w_full().gap(space.control_gap);
                if !timeline.clips.is_empty() {
                    content = content.child(self.render_clips(timeline, &frames, cx));
                }
                if !timeline.missing_video.is_empty() {
                    content = content.child(Surface::new().variant(SurfaceVariant::Inset).padding(space.control_gap).child(
                        self.render_missing_video(timeline, cx),
                    ));
                }
                ScrollRegion::new("assemble-film-scroll")
                    .child(content)
                    .into_any_element()
            }
        };

        let preview_label = if previewing {
            t!("assemble_film.action.stop_preview").to_string()
        } else {
            t!("assemble_film.action.preview").to_string()
        };
        let preview_button = action_button("assemble-film-preview", has_selection, cx)
            .label(preview_label)
            .outline()
            .with_size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_preview(window, cx);
            }));
        let preview_button = match disabled_tooltip.as_ref() {
            Some(tooltip) => preview_button.tooltip(tooltip.clone()),
            None => preview_button,
        };
        let generate_button = action_button(
            "assemble-film-render",
            has_selection && !rendering,
            cx,
        )
        .label(t!("assemble_film.action.generate").to_string())
        .primary()
        .loading(rendering)
        .with_size(ControlSize::Small)
        .on_click(cx.listener(|_, _, _, cx| {
            cx.emit(AssembleFilmEvent::StartRender);
        }));
        let generate_button = match disabled_tooltip {
            Some(tooltip) => generate_button.tooltip(tooltip),
            None => generate_button,
        };

        v_flex()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .child(frames.commit())
            .child(self.render_header(summary, cx))
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .when_some(preview_area, |area, preview| area.child(preview))
                    .child(div().flex_1().min_h_0().child(body)),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .justify_end()
                    .gap(space.control_gap)
                    .pt(space.control_gap)
                    .border_t(border_width)
                    .border_color(border_color)
                    .when(rendering, |row| {
                        row.child(
                            action_button("assemble-film-cancel", true, cx)
                                .label(t!("shell.action.cancel").to_string())
                                .ghost()
                                .with_size(ControlSize::Small)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(AssembleFilmEvent::CancelRender);
                                })),
                        )
                    })
                    .child(preview_button)
                    .child(generate_button),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ASSEMBLE_MEDIA_ASPECT, studio_media_source};
    use crate::design::media::frame::{MediaSource, MediaState};

    #[test]
    fn film_thumbnails_only_load_valid_project_paths() {
        for path in [None, Some(""), Some("../private.png")] {
            assert!(matches!(
                studio_media_source(path),
                MediaSource::Placeholder(MediaState::PosterUnavailable)
            ));
        }
        assert!(matches!(
            studio_media_source(Some("media/outputs/clip.mp4")),
            MediaSource::ProjectFile(path) if path.as_str() == "media/outputs/clip.mp4"
        ));
    }

    #[test]
    fn thumbnail_frames_keep_the_media_aspect_ratio() {
        assert!((ASSEMBLE_MEDIA_ASPECT - 16.0 / 9.0).abs() < f32::EPSILON);
    }
}
