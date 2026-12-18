use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use app::{AssetType, CancellationToken, WorkspacePath};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Size as ControlSize, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{FilmTimeline, SemanticSnapshot, SymbolId};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{
    MediaFit, MediaFrame, MediaItem, MediaSource, MediaState,
};
use crate::design::{
    EmptyState, EmptyStateVariant, IconButton, Row, ScrollRegion, Surface, SurfaceVariant, action_button,
    action_button_sized, typography,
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

pub struct AssembleFilmPanel {
    app_state: Entity<AppState>,
    cache: Entity<ThumbnailCache>,
    posters: FilmPosters,
    state: AssembleFilmState,
    media_revisions: Rc<RefCell<HashMap<String, u64>>>,
    cancel_token: Option<CancellationToken>,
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
    ) {
        self.state.refresh_timeline(snapshot, ordered_shots);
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
                .timeline
                .as_ref()
                .is_none_or(|timeline| timeline.clips.is_empty())
        {
            return None;
        }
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
            self.posters.replace(&[], cx);
            self.cache.update(cx, |cache, cx| {
                cache.replace_interest(Vec::new(), Vec::new(), window, cx)
            });
        }
    }

    pub fn reset_project_state(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.cancel_token.take() {
            cancel.cancel();
        }
        self.state = AssembleFilmState::new();
        self.media_revisions.borrow_mut().clear();
        self.cache.update(cx, |cache, cx| cache.clear(cx));
        cx.notify();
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
        for clip in &timeline.clips {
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
            let node_id = clip.node_id.clone();
            list = list.child(
                Row::new(SharedString::from(format!(
                    "assemble-film-clip-{}",
                    clip.node_id
                )))
                .multiline()
                .label(clip.title.clone())
                .leading(
                    div()
                        .w(ASSEMBLE_THUMBNAIL_WIDTH)
                        .flex_shrink_0()
                        .child(frames.frame(
                            media_id,
                            media_source,
                            AssetType::Video,
                            MediaFit::Cover,
                            ASSEMBLE_THUMBNAIL_WIDTH,
                            cx,
                        )),
                )
                .trailing(typography(
                    div().whitespace_nowrap().child(duration_label),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                ))
                .with_size(ControlSize::Small)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(AssembleFilmEvent::LocateNode(node_id.clone()));
                })),
            );
        }
        list.into_any_element()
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
            let node_id = shot.node_id.clone();
            rows = rows.child(
                Row::new(SharedString::from(format!(
                    "assemble-film-missing-{}",
                    shot.node_id
                )))
                .label(shot.title.clone())
                .with_size(ControlSize::Small)
                .trailing(
                    action_button_sized(
                        SharedString::from(format!("assemble-film-locate-{}", shot.node_id)),
                        true,
                        ControlSize::Small,
                        cx,
                    )
                    .label(t!("assemble_film.locate").to_string())
                    .icon(concept(Concept::Focus))
                    .ghost()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AssembleFilmEvent::LocateNode(node_id.clone()));
                    })),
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
        let total_duration_ms = timeline
            .as_ref()
            .map(|timeline| {
                timeline
                    .clips
                    .iter()
                    .filter_map(|clip| {
                        self.clip_duration(
                            &frames,
                            &clip.node_id,
                            &clip.visual_path,
                            clip.duration_ms,
                            cx,
                        )
                    })
                    .map(|duration| duration.as_millis() as u64)
                    .fold(0u64, u64::saturating_add)
            })
            .unwrap_or_default();
        let clip_count = timeline.as_ref().map_or(0, |timeline| timeline.clips.len());
        let summary = t!(
            "assemble_film.summary",
            clips = clip_count,
            duration = format::media_duration(duration_from_milliseconds(total_duration_ms))
        )
        .to_string();
        let has_clips = clip_count > 0;
        let rendering = self.state.rendering;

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

        let assemble_button = action_button("assemble-film-render", has_clips && !rendering, cx)
            .label(t!("assemble_film.action.assemble").to_string())
            .primary()
            .loading(rendering)
            .when(!has_clips, |button| {
                button.tooltip(t!("assemble_film.disabled.no_clips").to_string())
            })
            .with_size(ControlSize::Small)
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(AssembleFilmEvent::StartRender);
            }));

        v_flex()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .child(frames.commit())
            .child(self.render_header(summary, cx))
            .child(div().flex_1().min_h_0().child(body))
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
                    .child(assemble_button),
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
