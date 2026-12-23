use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::creative_workflow::{GeneratedSubtitles, SubtitleTimingSource};
use app::playback::{PlaybackSnapshot, PlaybackStatus};
use app::{
    AppError, AppHandle, AssetType, CancellationToken, FilmPreviewFile, ProjectEpoch, WorkspacePath,
};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Selectable as _, Size as ControlSize, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{
    FilmAudioClip, FilmAudioTrack, FilmClip, FilmDocument, FilmTimeline, SemanticSnapshot, SymbolId,
};
use rust_i18n::t;
use theme::{AppTheme, MediaBackdrop, ResolvedMode, TypographyRole};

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
    ActionButton, AppMenu, AppMenuItem, CheckboxField, EmptyState, EmptyStateVariant, FormSection,
    IconButton, InlineAlert, Row, ScrollRegion, SegmentedControl, SegmentedItem, SettingRow,
    StatusBadge, StatusTone, Surface, SurfaceVariant, SwitchField, action_button,
    action_button_sized, menu_item, typography,
};
use crate::format;
use crate::i18n::localize_error;
use crate::layout::HeightClass;
use crate::shell::menu_and_window::OpenSettings;
use crate::state::{AppState, AppStateEvent, ErrorCenter};
use crate::workspace::assemble_film::{
    AssembleFilmState, ClipTrimOverride, FilmAudioSource, TrimEdge, TrimStep, shifted_gain,
};

const ASSEMBLE_THUMBNAIL_WIDTH: Pixels = px(64.);
const ASSEMBLE_MEDIA_ASPECT: f32 = 16.0 / 9.0;
const THUMBNAIL_CACHE_BYTES: usize = 64 << 20;
const PREVIEW_VIEWPORT_HEIGHT_RATIO: f32 = 0.31;
const PREVIEW_SHORT_WARNING_REDUCTION: f32 = 0.045;
const PREVIEW_MIN_VIEWPORT_HEIGHT_RATIO: f32 = 0.18;
const PREVIEW_MIN_HEIGHT: Pixels = px(96.);
const UNREAD_CLIP_DURATION_MS: u64 = 3_600_000;
const GAIN_STEP_TENTHS_DB: i32 = 10;
const LOUDNESS_TARGETS_TENTHS_LUFS: [Option<i32>; 4] =
    [Some(-140), Some(-160), Some(-230), None];

#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewStage {
    content: Size<Pixels>,
    media_height: Pixels,
}

fn timeline_aspect_ratio(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        ASSEMBLE_MEDIA_ASPECT
    } else {
        width as f32 / height as f32
    }
}

fn preview_max_media_height(viewport_height: Pixels, warning_count: usize) -> Pixels {
    let reduction = match HeightClass::from_height(viewport_height) {
        HeightClass::Short => PREVIEW_SHORT_WARNING_REDUCTION * warning_count as f32,
        HeightClass::Regular => 0.,
    };
    let ratio =
        (PREVIEW_VIEWPORT_HEIGHT_RATIO - reduction).max(PREVIEW_MIN_VIEWPORT_HEIGHT_RATIO);
    (viewport_height * ratio).max(PREVIEW_MIN_HEIGHT)
}

fn fit_preview_stage(available_width: Pixels, max_height: Pixels, aspect: f32) -> PreviewStage {
    let aspect = if aspect.is_finite() && aspect > 0. {
        aspect
    } else {
        ASSEMBLE_MEDIA_ASPECT
    };
    let available_width = available_width.max(px(1.));
    let max_height = max_height.max(px(1.));
    let media_height = (available_width / aspect).min(max_height).max(px(1.));
    let content_width = (media_height * aspect).min(available_width).max(px(1.));
    PreviewStage {
        content: Size {
            width: content_width,
            height: media_height,
        },
        media_height,
    }
}

fn preview_controls_height(theme: &AppTheme) -> Pixels {
    theme.style.space.control_gap
        + theme.style.layout.floating_toolbar_height
        + theme.style.space.panel_padding
}

fn count_display(count: usize) -> String {
    format::integer(i64::try_from(count).unwrap_or(i64::MAX))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssembleFilmEvent {
    ClosePanel,
    LocateNode(String),
    InsertTitleCardAfter(String),
    RenderNode(String),
    StartRender,
    CancelRender,
    ExportSubtitles,
    FilmLoaded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FilmLocation {
    epoch: ProjectEpoch,
    canvas: SymbolId,
}

#[derive(Debug, Default)]
enum FilmStorage {
    #[default]
    Detached,
    Loading(FilmLocation),
    Ready(FilmLocation),
    Failed {
        location: FilmLocation,
        error: AppError,
    },
}

impl FilmStorage {
    fn location(&self) -> Option<&FilmLocation> {
        match self {
            Self::Detached => None,
            Self::Loading(location) | Self::Ready(location) | Self::Failed { location, .. } => {
                Some(location)
            }
        }
    }
}

enum FilmStorageRequest {
    Load(FilmLocation),
    Save(FilmLocation, FilmDocument),
}

type FilmStorageRequests = tokio::sync::mpsc::UnboundedSender<FilmStorageRequest>;

fn serve_film_storage(handle: AppHandle, cx: &mut Context<AssembleFilmPanel>) -> FilmStorageRequests {
    let (sender, mut requests) = tokio::sync::mpsc::unbounded_channel::<FilmStorageRequest>();
    cx.spawn(async move |this, cx| {
        let cancel = CancellationToken::new();
        while let Some(request) = requests.recv().await {
            match request {
                FilmStorageRequest::Load(location) => {
                    let result = handle
                        .load_canvas_film(&location.epoch, &location.canvas, &cancel)
                        .await;
                    let updated = this.update(cx, |panel, cx| {
                        panel.finish_film_load(location, result, cx);
                    });
                    if let Err(error) = updated {
                        logging::debug!(reason = %error, "assemble film load dropped");
                    }
                }
                FilmStorageRequest::Save(location, document) => {
                    if let Err(error) = handle
                        .save_canvas_film(&location.epoch, &location.canvas, &document, &cancel)
                        .await
                    {
                        cx.update(|cx| {
                            ErrorCenter::report("workspace.assemble_film.save", error, cx);
                        });
                    }
                }
            }
        }
    })
    .detach();
    sender
}

#[derive(PartialEq)]
struct SubtitleInputs {
    snapshot_version: Option<u64>,
    timeline: FilmTimeline,
    dialogue: Vec<FilmAudioClip>,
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
        size: Size<Pixels>,
        filmstrip: bool,
        cx: &App,
    ) -> impl IntoElement + use<> {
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
        let aspect = if size.height > px(0.) {
            size.width / size.height
        } else {
            ASSEMBLE_MEDIA_ASPECT
        };
        let interest = self.interest.clone();
        div()
            .relative()
            .w(size.width)
            .h(size.height)
            .child(
                MediaFrame::new(id, source)
                    .asset_type(kind)
                    .presentation(presentation)
                    .fit(fit)
                    .aspect(Some(aspect))
                    .paint_size(Some(size))
                    .filmstrip(filmstrip),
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

type PreviewRenderFuture =
    Pin<Box<dyn Future<Output = Result<FilmPreviewFile, AppError>> + 'static>>;
type PreviewRenderer = dyn Fn(
    FilmTimeline,
    Arc<dyn Fn(f32) + Send + Sync>,
    CancellationToken,
) -> PreviewRenderFuture
    + 'static;

struct ClipPreview {
    clips: Vec<FilmClip>,
    index: usize,
    window: AnyWindowHandle,
    player: Option<Entity<VideoPlayer>>,
    subscription: Option<Subscription>,
}

enum FilmPreviewState {
    Preparing {
        timeline: FilmTimeline,
        audible: FilmDocument,
        progress: f32,
        cancel: CancellationToken,
        generation: u64,
        window: AnyWindowHandle,
    },
    Ready {
        timeline: FilmTimeline,
        audible: FilmDocument,
        file: FilmPreviewFile,
        player: Entity<VideoPlayer>,
        subscription: Option<Subscription>,
        current_index: usize,
    },
    Fallback(ClipPreview),
    Error {
        error: AppError,
    },
}

pub struct AssembleFilmPanel {
    app_state: Entity<AppState>,
    cache: Entity<ThumbnailCache>,
    posters: FilmPosters,
    state: AssembleFilmState,
    film_storage: FilmStorage,
    film_requests: FilmStorageRequests,
    subtitle_inputs: Option<SubtitleInputs>,
    subtitles: Option<GeneratedSubtitles>,
    media_revisions: Rc<RefCell<HashMap<String, u64>>>,
    cancel_token: Option<CancellationToken>,
    preview: Option<FilmPreviewState>,
    preview_generation: u64,
    preview_renderer: Option<Rc<PreviewRenderer>>,
    clip_scroll: ScrollHandle,
    trim_editor: Option<String>,
    measured_width: Option<Pixels>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AssembleFilmPanel {
    pub fn new(app_state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let handle = app_state.read(cx).handle().clone();
        let cache = cx.new(|cx| ThumbnailCache::new(handle.clone(), THUMBNAIL_CACHE_BYTES, cx));
        let extractor = ExtractionService::ensure(cx, Some(handle.clone()));
        let film_requests = serve_film_storage(handle, cx);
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
            film_storage: FilmStorage::default(),
            film_requests,
            subtitle_inputs: None,
            subtitles: None,
            media_revisions: Rc::new(RefCell::new(HashMap::new())),
            cancel_token: None,
            preview: None,
            preview_generation: 0,
            preview_renderer: None,
            clip_scroll: ScrollHandle::new(),
            trim_editor: None,
            measured_width: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        }
    }

    pub fn with_preview_renderer(
        mut self,
        renderer: impl Fn(
            FilmTimeline,
            Arc<dyn Fn(f32) + Send + Sync>,
            CancellationToken,
        ) -> Pin<Box<dyn Future<Output = Result<FilmPreviewFile, AppError>> + 'static>>
        + 'static,
    ) -> Self {
        let renderer: Rc<PreviewRenderer> = Rc::new(renderer);
        self.preview_renderer = Some(renderer);
        self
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

    pub fn is_loading_film(&self) -> bool {
        matches!(self.film_storage, FilmStorage::Loading(_))
    }

    pub fn open_canvas_film(&mut self, canvas: Option<SymbolId>, cx: &mut Context<Self>) {
        let epoch = self.app_state.read(cx).handle().project_epoch().ok();
        let location = canvas
            .zip(epoch)
            .map(|(canvas, epoch)| FilmLocation { epoch, canvas });
        if self.film_storage.location() == location.as_ref() {
            return;
        }
        self.stop_preview(cx);
        self.state.document = FilmDocument::default();
        self.trim_editor = None;
        self.film_storage = FilmStorage::Detached;
        if let Some(location) = location {
            self.load_film(location, cx);
        }
    }

    fn load_film(&mut self, location: FilmLocation, cx: &mut Context<Self>) {
        self.film_storage = FilmStorage::Loading(location.clone());
        self.request_film_storage(FilmStorageRequest::Load(location));
        cx.notify();
    }

    fn retry_film_load(&mut self, cx: &mut Context<Self>) {
        if let Some(location) = self.film_storage.location().cloned() {
            self.load_film(location, cx);
        }
    }

    fn request_film_storage(&self, request: FilmStorageRequest) {
        if self.film_requests.send(request).is_err() {
            logging::warn!("assemble film storage is unavailable");
        }
    }

    fn finish_film_load(
        &mut self,
        location: FilmLocation,
        result: Result<Option<FilmDocument>, AppError>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(&self.film_storage, FilmStorage::Loading(active) if *active == location) {
            return;
        }
        match result {
            Ok(document) => {
                self.state.document = document.unwrap_or_default();
                self.film_storage = FilmStorage::Ready(location);
                self.measure_audio(cx);
                cx.emit(AssembleFilmEvent::FilmLoaded);
            }
            Err(error) => self.film_storage = FilmStorage::Failed { location, error },
        }
        cx.notify();
    }

    fn edit_film(
        &mut self,
        edit: impl FnOnce(&mut AssembleFilmState) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_loading_film() || !edit(&mut self.state) {
            return false;
        }
        if matches!(
            self.preview.as_ref(),
            Some(FilmPreviewState::Preparing { .. })
        ) && !self.preview_selection_matches()
        {
            self.stop_preview(cx);
        }
        self.refresh_subtitle_timing(cx);
        if let FilmStorage::Ready(location) = &self.film_storage {
            self.request_film_storage(FilmStorageRequest::Save(
                location.clone(),
                self.state.document.clone(),
            ));
        }
        cx.notify();
        true
    }

    fn attach_audio(
        &mut self,
        track: FilmAudioTrack,
        source: &FilmAudioSource,
        cx: &mut Context<Self>,
    ) {
        if self.edit_film(|state| state.attach_audio(track, source), cx) {
            self.measure_audio(cx);
        }
    }

    fn measure_audio(&mut self, cx: &mut Context<Self>) {
        for audio_path in self.state.unmeasured_audio_paths() {
            let handle = self.app_state.read(cx).handle().clone();
            let location = self.film_storage.location().cloned();
            cx.spawn(async move |this, cx| {
                let result = handle.probe_film_audio_duration_ms(&audio_path).await;
                let updated = this.update(cx, |panel, cx| {
                    if panel.film_storage.location() != location.as_ref() {
                        return;
                    }
                    match result {
                        Ok(duration_ms) => {
                            panel.edit_film(
                                |state| state.set_audio_duration(&audio_path, duration_ms),
                                cx,
                            );
                        }
                        Err(error) if error.code().as_str() == "media.capability_unavailable" => {
                            logging::debug!("assemble film audio duration needs ffprobe");
                        }
                        Err(error) => {
                            ErrorCenter::report("workspace.assemble_film.audio", error, cx);
                        }
                    }
                });
                if let Err(error) = updated {
                    logging::debug!(reason = %error, "assemble film audio duration dropped");
                }
            })
            .detach();
        }
    }

    fn refresh_subtitle_timing(&mut self, cx: &App) {
        let app_state = self.app_state.read(cx);
        let dialogue = self.state.document.tracks.dialogue.clone();
        let inputs = self
            .state
            .selected_timeline()
            .filter(|timeline| {
                !timeline.clips.is_empty()
                    && (dialogue.is_empty()
                        || timeline.clips.iter().all(|clip| clip.duration_ms.is_some()))
            })
            .map(|mut timeline| {
                for clip in &mut timeline.clips {
                    clip.duration_ms.get_or_insert(UNREAD_CLIP_DURATION_MS);
                }
                SubtitleInputs {
                    snapshot_version: app_state.semantic_snapshot_version(),
                    timeline,
                    dialogue,
                }
            });
        if self.subtitle_inputs == inputs {
            return;
        }
        self.subtitles = inputs.as_ref().and_then(|inputs| {
            match app_state
                .handle()
                .film_subtitles(&inputs.timeline, &inputs.dialogue)
            {
                Ok(subtitles) => Some(subtitles),
                Err(error) => {
                    logging::debug!(
                        error.code = %error.code(),
                        "assemble film subtitle timing unavailable"
                    );
                    None
                }
            }
        });
        self.subtitle_inputs = inputs;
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
            if matches!(
                self.preview.as_ref(),
                Some(FilmPreviewState::Preparing { .. })
            ) {
                self.stop_preview(cx);
            } else {
                self.scroll_current_clip_into_view();
                cx.notify();
            }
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
        self.state.audio_sources = self
            .film_storage
            .location()
            .map(|location| FilmAudioSource::on_canvas(snapshot, &location.canvas))
            .unwrap_or_default();
        if self.edit_film(AssembleFilmState::follow_adopted_audio, cx) {
            self.measure_audio(cx);
        }
        self.refresh_subtitle_timing(cx);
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
        self.film_storage = FilmStorage::Detached;
        self.state.open = false;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn begin_render(&mut self, cx: &mut Context<Self>) -> Option<CancellationToken> {
        if self.state.rendering
            || self.is_loading_film()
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
        self.film_storage = FilmStorage::Detached;
        self.subtitle_inputs = None;
        self.subtitles = None;
        self.trim_editor = None;
        self.media_revisions.borrow_mut().clear();
        self.cache.update(cx, |cache, cx| cache.clear(cx));
        cx.notify();
    }

    fn next_preview_generation(&mut self) -> u64 {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_generation
    }

    fn start_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_loading_film() {
            return;
        }
        let Some(timeline) = self
            .state
            .selected_timeline()
            .filter(|timeline| !timeline.clips.is_empty())
        else {
            self.stop_preview(cx);
            return;
        };
        self.stop_preview(cx);
        let generation = self.next_preview_generation();
        let cancel = CancellationToken::new();
        let window_handle = window.window_handle();
        self.preview = Some(FilmPreviewState::Preparing {
            timeline: timeline.clone(),
            audible: self.state.document.audible(),
            progress: 0.0,
            cancel: cancel.clone(),
            generation,
            window: window_handle,
        });
        cx.notify();
        let (progress_sender, mut progress_receiver) =
            tokio::sync::mpsc::unbounded_channel::<f32>();
        let progress_callback: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |fraction: f32| {
            if progress_sender.send(fraction).is_err() {
                logging::debug!("assemble film preview progress receiver unavailable");
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(fraction) = progress_receiver.recv().await {
                let updated = this.update(cx, |panel, cx| {
                    panel.set_preview_progress(generation, fraction, cx)
                });
                if let Err(error) = updated {
                    logging::debug!(
                        reason = %error,
                        "assemble film preview progress update dropped"
                    );
                    break;
                }
            }
        })
        .detach();
        let renderer = self.preview_renderer.clone();
        let app_handle = self.app_state.read(cx).handle().clone();
        let render_timeline = timeline;
        let render_document = self.state.document.clone();
        let render_cancel = cancel;
        let render_progress = progress_callback;
        cx.spawn(async move |this, cx| {
            let result = match renderer {
                Some(render) => {
                    render(render_timeline.clone(), render_progress, render_cancel).await
                }
                None => {
                    app_handle
                        .render_film_preview(
                            &render_timeline,
                            &render_document,
                            render_progress,
                            &render_cancel,
                        )
                        .await
                }
            };
            match result {
                Ok(file) => {
                    let markers = file
                        .clip_starts_ms
                        .iter()
                        .map(|start| duration_from_milliseconds(*start))
                        .collect::<Vec<_>>();
                    let path = file.path.clone();
                    let label = SharedString::from(t!("assemble_film.title").into_owned());
                    let player_result = window_handle.update(cx, move |_, window, cx| {
                        let source = PlaybackSource::new(path)
                            .label(label)
                            .origin(PlaybackOrigin::Viewer);
                        cx.new(|cx| {
                            VideoPlayer::new(
                                ElementId::Name("assemble-film-preview-player".into()),
                                source,
                                window,
                                cx,
                            )
                            .play_on_ready()
                            .loop_(false)
                            .markers(markers)
                        })
                    });
                    match player_result {
                        Ok(player) => {
                            let updated = this.update(cx, |panel, cx| {
                                panel.install_ready_preview(generation, file, player, cx)
                            });
                            if let Err(error) = updated {
                                logging::debug!(
                                    reason = %error,
                                    "assemble film preview install dropped"
                                );
                            }
                        }
                        Err(error) => {
                            logging::debug!(
                                reason = %error,
                                "assemble film preview window unavailable"
                            );
                            let updated = this.update(cx, |panel, cx| {
                                panel.abort_preview_render(generation, cx)
                            });
                            if let Err(error) = updated {
                                logging::debug!(
                                    reason = %error,
                                    "assemble film preview abort update dropped"
                                );
                            }
                        }
                    }
                }
                Err(error) => {
                    let updated = this.update(cx, |panel, cx| {
                        panel.fail_preview_render(generation, error, cx)
                    });
                    if let Err(error) = updated {
                        logging::debug!(
                            reason = %error,
                            "assemble film preview failure update dropped"
                        );
                    }
                }
            }
        })
        .detach();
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
        let Some(state) = self.preview.take() else {
            return;
        };
        match state {
            FilmPreviewState::Preparing { cancel, .. } => cancel.cancel(),
            FilmPreviewState::Ready {
                subscription,
                player,
                ..
            } => {
                drop(subscription);
                player.update(cx, |player, cx| player.close(cx));
            }
            FilmPreviewState::Fallback(preview) => {
                drop(preview.subscription);
                if let Some(player) = preview.player {
                    player.update(cx, |player, cx| player.close(cx));
                }
            }
            FilmPreviewState::Error { .. } => {}
        }
        cx.notify();
    }

    fn set_preview_progress(
        &mut self,
        generation: u64,
        fraction: f32,
        cx: &mut Context<Self>,
    ) {
        if !fraction.is_finite() {
            return;
        }
        let next = fraction.clamp(0., 1.);
        let Some(FilmPreviewState::Preparing {
            progress,
            generation: active,
            ..
        }) = self.preview.as_mut()
        else {
            return;
        };
        if *active != generation || preview_percent(*progress) == preview_percent(next) {
            return;
        }
        *progress = next;
        cx.notify();
    }

    fn install_ready_preview(
        &mut self,
        generation: u64,
        file: FilmPreviewFile,
        player: Entity<VideoPlayer>,
        cx: &mut Context<Self>,
    ) {
        let (timeline, audible) = match self.preview.as_ref() {
            Some(FilmPreviewState::Preparing {
                timeline,
                audible,
                generation: active,
                ..
            }) if *active == generation => (timeline.clone(), audible.clone()),
            _ => {
                player.update(cx, |player, cx| player.close(cx));
                return;
            }
        };
        self.show_ready_preview(timeline, audible, file, player, cx);
    }

    fn show_ready_preview(
        &mut self,
        timeline: FilmTimeline,
        audible: FilmDocument,
        file: FilmPreviewFile,
        player: Entity<VideoPlayer>,
        cx: &mut Context<Self>,
    ) {
        let current_index =
            clip_index_for_position(&file.clip_starts_ms, player.read(cx).snapshot().position);
        let subscription = cx.observe(&player, |this, player, cx| {
            this.preview_player_observed(&player, cx);
        });
        self.preview = Some(FilmPreviewState::Ready {
            timeline,
            audible,
            file,
            player,
            subscription: Some(subscription),
            current_index,
        });
        self.scroll_current_clip_into_view();
        cx.notify();
    }

    fn fail_preview_render(
        &mut self,
        generation: u64,
        error: AppError,
        cx: &mut Context<Self>,
    ) {
        let (timeline, window, active) = match self.preview.as_ref() {
            Some(FilmPreviewState::Preparing {
                timeline,
                window,
                generation: active,
                ..
            }) => (timeline.clone(), *window, *active),
            _ => return,
        };
        if active != generation {
            return;
        }
        if error.code().as_str() == "app.cancelled" {
            self.preview = None;
            cx.notify();
            return;
        }
        if error.code().as_str() == "media.capability_unavailable" {
            self.enter_fallback_preview(timeline, window, cx);
            return;
        }
        self.preview = Some(FilmPreviewState::Error { error });
        cx.notify();
    }

    fn enter_fallback_preview(
        &mut self,
        timeline: FilmTimeline,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview = Some(FilmPreviewState::Fallback(ClipPreview {
            clips: timeline.clips,
            index: 0,
            window,
            player: None,
            subscription: None,
        }));
        cx.notify();
        self.resolve_preview_clip(0, cx);
    }

    fn abort_preview_render(&mut self, generation: u64, cx: &mut Context<Self>) {
        let matches = matches!(
            self.preview.as_ref(),
            Some(FilmPreviewState::Preparing {
                generation: active,
                ..
            }) if *active == generation
        );
        if matches {
            self.preview_generation = self.preview_generation.wrapping_add(1);
            self.preview = None;
            cx.notify();
        }
    }

    fn set_clip_selected(&mut self, node_id: &str, selected: bool, cx: &mut Context<Self>) {
        if self.edit_film(|state| state.set_clip_selected(node_id, selected), cx) {
            self.scroll_current_clip_into_view();
        }
    }

    fn set_clip_trim(&mut self, clip: &FilmClip, trim: ClipTrimOverride, cx: &mut Context<Self>) {
        self.edit_film(|state| state.set_clip_trim(clip, trim), cx);
    }

    fn toggle_trim_editor(&mut self, node_id: &str, cx: &mut Context<Self>) {
        self.trim_editor = if self.trim_editor.as_deref() == Some(node_id) {
            None
        } else {
            Some(node_id.to_owned())
        };
        cx.notify();
    }

    fn preview_attempt_active(&self, generation: u64, index: usize) -> bool {
        self.preview_generation == generation
            && matches!(
                self.preview.as_ref(),
                Some(FilmPreviewState::Fallback(preview)) if preview.index == index
            )
    }

    fn resolve_preview_clip(&mut self, index: usize, cx: &mut Context<Self>) {
        let (clip, window_handle) = match self.preview.as_ref() {
            Some(FilmPreviewState::Fallback(preview)) => {
                (preview.clips.get(index).cloned(), preview.window)
            }
            _ => return,
        };
        let Some(clip) = clip else {
            self.stop_preview(cx);
            return;
        };
        if let Some(FilmPreviewState::Fallback(preview)) = self.preview.as_mut() {
            preview.index = index;
        }
        self.scroll_current_clip_into_view();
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
        let has_next = match self.preview.as_ref() {
            Some(FilmPreviewState::Fallback(preview)) => next < preview.clips.len(),
            _ => false,
        };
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
            Some(FilmPreviewState::Fallback(preview)) => {
                (preview.player.take(), preview.subscription.take())
            }
            _ => {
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
        if let Some(FilmPreviewState::Fallback(preview)) = self.preview.as_mut() {
            preview.player = Some(player);
            preview.subscription = Some(subscription);
        }
        cx.notify();
    }

    fn preview_player_observed(&mut self, player: &Entity<VideoPlayer>, cx: &mut Context<Self>) {
        let ready_update = match self.preview.as_ref() {
            Some(FilmPreviewState::Ready {
                player: current,
                file,
                current_index,
                ..
            }) if current.entity_id() == player.entity_id() => Some((
                *current_index,
                clip_index_for_position(
                    &file.clip_starts_ms,
                    player.read(cx).snapshot().position,
                ),
            )),
            _ => None,
        };
        if let Some((current_index, next_index)) = ready_update {
            if current_index != next_index {
                if let Some(FilmPreviewState::Ready { current_index, .. }) =
                    self.preview.as_mut()
                {
                    *current_index = next_index;
                }
                self.scroll_current_clip_into_view();
                cx.notify();
            }
            return;
        }
        let is_fallback = matches!(
            self.preview.as_ref(),
            Some(FilmPreviewState::Fallback(preview))
                if preview
                    .player
                    .as_ref()
                    .is_some_and(|current| current.entity_id() == player.entity_id())
        );
        if !is_fallback {
            return;
        }
        if player.read(cx).snapshot().status != PlaybackStatus::Ended {
            return;
        }
        let next_index = match self.preview.as_ref() {
            Some(FilmPreviewState::Fallback(preview))
                if preview.index + 1 < preview.clips.len() =>
            {
                preview.index + 1
            }
            _ => return,
        };
        let (previous_player, previous_subscription) = match self.preview.as_mut() {
            Some(FilmPreviewState::Fallback(preview)) => {
                (preview.player.take(), preview.subscription.take())
            }
            _ => return,
        };
        drop(previous_subscription);
        if let Some(previous_player) = previous_player {
            previous_player.update(cx, |player, cx| player.close(cx));
            drop(previous_player);
        }
        self.resolve_preview_clip(next_index, cx);
    }

    fn seek_preview_to(&mut self, start_ms: u64, cx: &mut Context<Self>) {
        let Some(FilmPreviewState::Ready { player, file, .. }) = self.preview.as_ref() else {
            return;
        };
        let player = player.clone();
        let starts = file.clip_starts_ms.clone();
        let target = duration_from_milliseconds(start_ms);
        let index = clip_index_for_position(&starts, target);
        player.update(cx, |player, cx| player.seek(target, cx));
        if let Some(FilmPreviewState::Ready { current_index, .. }) = self.preview.as_mut() {
            *current_index = index;
        }
        self.scroll_current_clip_into_view();
        cx.notify();
    }

    fn scroll_current_clip_into_view(&self) {
        let node_id = match self.preview.as_ref() {
            Some(FilmPreviewState::Ready {
                timeline,
                current_index,
                ..
            }) => timeline
                .clips
                .get(*current_index)
                .map(|clip| clip.node_id.as_str()),
            Some(FilmPreviewState::Fallback(preview)) => preview
                .clips
                .get(preview.index)
                .map(|clip| clip.node_id.as_str()),
            _ => None,
        };
        let Some(node_id) = node_id else {
            return;
        };
        let Some(index) = self.state.timeline.as_ref().and_then(|timeline| {
            timeline
                .clips
                .iter()
                .position(|clip| clip.node_id == node_id)
        }) else {
            return;
        };
        self.clip_scroll.scroll_to_item(index);
    }

    fn preview_clip_start(&self, node_id: &str) -> Option<u64> {
        match self.preview.as_ref() {
            Some(FilmPreviewState::Ready { timeline, file, .. }) => timeline
                .clips
                .iter()
                .position(|clip| clip.node_id == node_id)
                .and_then(|index| file.clip_starts_ms.get(index).copied()),
            _ => None,
        }
    }

    fn preview_selection_matches(&self) -> bool {
        let Some(current) = self.state.selected_timeline() else {
            return false;
        };
        match self.preview.as_ref() {
            Some(
                FilmPreviewState::Preparing {
                    timeline, audible, ..
                }
                | FilmPreviewState::Ready {
                    timeline, audible, ..
                },
            ) => timeline.clips == current.clips && *audible == self.state.document.audible(),
            Some(FilmPreviewState::Fallback(preview)) => preview.clips == current.clips,
            _ => true,
        }
    }

    pub fn snapshot_preview_preparing(
        &mut self,
        progress: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self
            .state
            .selected_timeline()
            .filter(|timeline| !timeline.clips.is_empty())
        else {
            return;
        };
        self.stop_preview(cx);
        let generation = self.next_preview_generation();
        self.preview = Some(FilmPreviewState::Preparing {
            timeline,
            audible: self.state.document.audible(),
            progress: progress.clamp(0., 1.),
            cancel: CancellationToken::new(),
            generation,
            window: window.window_handle(),
        });
        cx.notify();
    }

    pub fn snapshot_preview_ready(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(timeline) = self
            .state
            .selected_timeline()
            .filter(|timeline| !timeline.clips.is_empty())
        else {
            return Err("assemble-film-ready requires a non-empty timeline".to_owned());
        };
        let Some(project_directory) = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf())
        else {
            return Err("assemble-film-ready requires an open project".to_owned());
        };
        let Some(file) = snapshot_preview_file(&project_directory, &timeline) else {
            return Err("assemble-film-ready sample clip path is invalid".to_owned());
        };
        self.stop_preview(cx);
        let markers = file
            .clip_starts_ms
            .iter()
            .map(|start| duration_from_milliseconds(*start))
            .collect::<Vec<_>>();
        let path = file.path.clone();
        let label = SharedString::from(t!("assemble_film.title").into_owned());
        let source = PlaybackSource::new(path)
            .label(label)
            .origin(PlaybackOrigin::Viewer);
        let player = cx.new(|cx| {
            VideoPlayer::new(
                ElementId::Name("assemble-film-preview-player".into()),
                source,
                window,
                cx,
            )
            .autoplay_muted(false)
            .loop_(false)
            .markers(markers)
        });
        let audible = self.state.document.audible();
        self.show_ready_preview(timeline, audible, file, player, cx);
        Ok(())
    }

    pub fn snapshot_preview_timeline_duration(&self) -> Option<Duration> {
        self.state
            .selected_timeline()
            .filter(|timeline| !timeline.clips.is_empty())
            .map(|timeline| duration_from_milliseconds(timeline.total_duration_ms))
    }

    pub fn snapshot_preview_playback(&self, cx: &App) -> Option<PlaybackSnapshot> {
        let FilmPreviewState::Ready { player, .. } = self.preview.as_ref()? else {
            return None;
        };
        let player = player.read(cx);
        player.session()?;
        Some(player.snapshot().clone())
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
                    .child(
                        typography(
                            div().truncate().child(t!("assemble_film.title").to_string()),
                            TypographyRole::PanelTitle,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.primary),
                    )
                    .child(
                        typography(
                            div().truncate().child(summary),
                            TypographyRole::Caption,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary),
                    ),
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

    fn render_clip_trim(
        &self,
        clip: &FilmClip,
        full_ms: Option<u64>,
        fps: u32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let node_id = clip.node_id.as_str();
        let trim = self.state.clip_trim(clip);
        let trimmed = trim != ClipTrimOverride::default();
        let expanded = self.trim_editor.as_deref() == Some(node_id);
        let button = |name: &str, cx: &App| {
            action_button_sized(
                SharedString::from(format!("assemble-film-trim-{name}-{node_id}")),
                true,
                ControlSize::Small,
                cx,
            )
            .flex_shrink_0()
        };
        let toggle_node_id = node_id.to_owned();
        let mut summary = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(space.control_gap)
            .child(
                button("toggle", cx)
                    .label(t!("assemble_film.trim.edit").to_string())
                    .accessibility_label(
                        t!("assemble_film.trim.edit_clip", title = clip.title.clone()).to_string(),
                    )
                    .aria_expanded(expanded)
                    .selected(expanded)
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_trim_editor(&toggle_node_id, cx);
                    })),
            );
        if trimmed {
            let reset_clip = clip.clone();
            summary = summary.child(
                button("reset", cx)
                    .label(t!("assemble_film.trim.reset").to_string())
                    .accessibility_label(
                        t!("assemble_film.trim.reset_clip", title = clip.title.clone())
                            .to_string(),
                    )
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_clip_trim(&reset_clip, ClipTrimOverride::default(), cx);
                    })),
            );
        }
        let suggestion = trim.stepped(
            TrimEdge::Start,
            TrimStep::Frames(i64::from(clip.suggested_head_trim_frames)),
            full_ms.unwrap_or(u64::MAX),
            fps,
        );
        if clip.suggested_head_trim_frames > 0 && trim.trim_start_ms == 0 && suggestion != trim {
            let suggestion_clip = clip.clone();
            summary = summary.child(
                button("suggestion", cx)
                    .label(t!("assemble_film.trim.duplicate_frame").to_string())
                    .tooltip(t!("assemble_film.trim.duplicate_frame_hint").to_string())
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_clip_trim(&suggestion_clip, suggestion, cx);
                    })),
            );
        }
        if clip.freeze_pad_ms > 0 {
            summary = summary.child(
                StatusBadge::new(
                    StatusTone::Info,
                    t!(
                        "assemble_film.trim.freeze_padded",
                        milliseconds = milliseconds_display(clip.freeze_pad_ms)
                    )
                    .to_string(),
                )
                .id(SharedString::from(format!("assemble-film-freeze-pad-{node_id}"))),
            );
        }
        let mut area = v_flex()
            .w_full()
            .min_w_0()
            .gap(space.field_detail_gap)
            .px(space.control_padding_x)
            .child(summary);
        if expanded {
            area = area
                .child(self.render_trim_edge(clip, TrimEdge::Start, full_ms, fps, cx))
                .child(self.render_trim_edge(clip, TrimEdge::End, full_ms, fps, cx));
        }
        area.into_any_element()
    }

    fn render_trim_edge(
        &self,
        clip: &FilmClip,
        edge: TrimEdge,
        full_ms: Option<u64>,
        fps: u32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let trim = self.state.clip_trim(clip);
        let (edge_name, edge_label, position_ms) = match edge {
            TrimEdge::Start => (
                "start",
                t!("assemble_film.trim.start"),
                Some(trim.trim_start_ms),
            ),
            TrimEdge::End => (
                "end",
                t!("assemble_film.trim.end"),
                trim.trim_end_ms.or(full_ms),
            ),
        };
        let position = position_ms.map_or_else(
            || t!("assemble_film.duration_unknown").to_string(),
            |position| {
                t!(
                    "assemble_film.trim.position",
                    milliseconds = milliseconds_display(position)
                )
                .to_string()
            },
        );
        let caption = |text: String, color: Hsla, cx: &App| {
            typography(
                div().flex_shrink_0().whitespace_nowrap(),
                TypographyRole::Caption,
                ControlSize::Small,
                cx,
            )
            .text_color(color)
            .child(text)
        };
        let secondary = theme.colors.text.secondary;
        let primary = theme.colors.text.primary;
        let step_button = |name: &str, label: String, step: TrimStep, cx: &Context<Self>| {
            let next = full_ms
                .map(|full_ms| trim.stepped(edge, step, full_ms, fps))
                .filter(|next| *next != trim);
            let stepped_clip = clip.clone();
            let button = action_button_sized(
                SharedString::from(format!(
                    "assemble-film-trim-{edge_name}-{name}-{}",
                    clip.node_id
                )),
                next.is_some(),
                ControlSize::Small,
                cx,
            )
            .accessibility_label(format!("{edge_label} {label}"))
            .label(label)
            .outline()
            .flex_shrink_0()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(next) = next {
                    this.set_clip_trim(&stepped_clip, next, cx);
                }
            }));
            if full_ms.is_none() {
                button.tooltip(t!("assemble_film.trim.unknown_duration").to_string())
            } else if next.is_none() {
                button.tooltip(t!("assemble_film.trim.limit").to_string())
            } else {
                button
            }
        };
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(space.control_gap)
            .child(caption(edge_label.to_string(), secondary, cx))
            .child(step_button(
                "back-100ms",
                t!("assemble_film.trim.back_100ms").to_string(),
                TrimStep::Milliseconds(-100),
                cx,
            ))
            .child(step_button(
                "back-frame",
                t!("assemble_film.trim.back_frame").to_string(),
                TrimStep::Frames(-1),
                cx,
            ))
            .child(caption(position, primary, cx))
            .child(step_button(
                "forward-frame",
                t!("assemble_film.trim.forward_frame").to_string(),
                TrimStep::Frames(1),
                cx,
            ))
            .child(step_button(
                "forward-100ms",
                t!("assemble_film.trim.forward_100ms").to_string(),
                TrimStep::Milliseconds(100),
                cx,
            ))
            .into_any_element()
    }

    fn render_clips(
        &self,
        timeline: &FilmTimeline,
        frames: &FilmFrames,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let current_node_id = match self.preview.as_ref() {
            Some(FilmPreviewState::Ready {
                timeline,
                current_index,
                ..
            }) => timeline
                .clips
                .get(*current_index)
                .map(|clip| clip.node_id.clone()),
            Some(FilmPreviewState::Fallback(preview)) => preview
                .clips
                .get(preview.index)
                .map(|clip| clip.node_id.clone()),
            _ => None,
        };
        let mut rows = Vec::with_capacity(timeline.clips.len());
        for (index, clip) in self.state.trimmed_clips().iter().enumerate() {
            let selected = self.state.is_clip_selected(&clip.node_id);
            let current = current_node_id.as_deref() == Some(clip.node_id.as_str());
            let seek_start_ms = selected
                .then(|| self.preview_clip_start(&clip.node_id))
                .flatten();
            let media_source = studio_media_source(Some(&clip.visual_path));
            let media_id = SharedString::from(format!("assemble-film-media-{}", clip.node_id));
            let thumbnail_size = Size {
                width: ASSEMBLE_THUMBNAIL_WIDTH,
                height: ASSEMBLE_THUMBNAIL_WIDTH / ASSEMBLE_MEDIA_ASPECT,
            };
            let order_label = SharedString::from(
                t!(
                    "assemble_film.clip.order",
                    index = count_display(index + 1)
                )
                .into_owned(),
            );
            let full_duration = self.clip_duration(
                frames,
                &clip.node_id,
                &clip.visual_path,
                clip.duration_ms,
                cx,
            );
            let duration_label = trimmed_duration(clip, full_duration)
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
                        typography(
                            div().flex_shrink_0().whitespace_nowrap(),
                            TypographyRole::Metadata,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary)
                        .child(order_label),
                    )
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
                                thumbnail_size,
                                true,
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
            .selected(current)
            .region_focused(current)
            .with_size(ControlSize::Small)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(start_ms) = seek_start_ms {
                    this.seek_preview_to(start_ms, cx);
                } else {
                    cx.emit(AssembleFilmEvent::LocateNode(node_id.clone()));
                }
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
            if selected {
                let full_ms = full_duration
                    .and_then(|duration| u64::try_from(duration.as_millis()).ok());
                group = group.child(self.render_clip_trim(clip, full_ms, timeline.fps, cx));
            }
            if index + 1 < timeline.clips.len() {
                let plus_node_id = clip.node_id.clone();
                let plus = IconButton::new(
                    SharedString::from(format!("assemble-film-insert-after-{}", clip.node_id)),
                    concept(Concept::Add),
                    insert_label.clone(),
                )
                .with_size(ControlSize::Small)
                .tooltip(insert_label)
                .reveal_on_hover(group_id.clone())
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
                        .child(plus),
                );
            }
            rows.push(group.into_any_element());
        }
        rows
    }

    fn render_stale_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        InlineAlert::new(
            "assemble-film-preview-stale",
            SharedString::from(t!("assemble_film.preview.stale").into_owned()),
        )
        .tone(StatusTone::Warning)
        .action(
            action_button("assemble-film-preview-regenerate", true, cx)
                .label(t!("assemble_film.preview.regenerate").to_string())
                .outline()
                .with_size(ControlSize::Small)
                .on_click(cx.listener(|this, _, window, cx| this.start_preview(window, cx))),
        )
        .into_any_element()
    }

    fn render_preview(
        &self,
        frames: &FilmFrames,
        preview_stage: PreviewStage,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let preview = self.preview.as_ref()?;
        let theme = cx.global::<AppTheme>().clone();
        let space = theme.style.space.clone();
        let backdrop = match theme.mode {
            ResolvedMode::Light => MediaBackdrop::Light,
            ResolvedMode::Dark => MediaBackdrop::Dark,
        };
        let preview_frame = |height: Pixels| {
            div()
                .w_full()
                .h(height)
                .overflow_hidden()
                .rounded(theme.style.radius.sm)
                .bg(theme.media_backdrop(backdrop))
        };
        let caption = |text: String, cx: &App| {
            typography(
                div()
                    .id("assemble-film-preview-caption")
                    .test_support()
                    .w_full()
                    .truncate(),
                TypographyRole::Control,
                ControlSize::Small,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(text)
        };
        match preview {
            FilmPreviewState::Preparing {
                timeline, progress, ..
            } => {
                let percent = preview_percent(*progress);
                let progress_label = SharedString::from(
                    t!(
                        "assemble_film.preview.preparing",
                        percent = format::percentage(percent)
                    )
                    .to_string(),
                );
                let mut frame = preview_frame(preview_stage.media_height).relative();
                if let Some(clip) = timeline.clips.first() {
                    let media_source = studio_media_source(Some(&clip.visual_path));
                    let media_id = SharedString::from(format!(
                        "assemble-film-preview-poster-{}",
                        clip.node_id
                    ));
                    frame = frame.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(theme.style.disabled_opacity())
                            .child(frames.frame(
                                media_id,
                                media_source,
                                AssetType::Video,
                                MediaFit::Contain,
                                preview_stage.content,
                                false,
                                cx,
                            )),
                    );
                }
                let preparing_text = typography(
                    div().id("assemble-film-preview-preparing").test_support(),
                    TypographyRole::Control,
                    ControlSize::Small,
                    cx,
                )
                .child(progress_label.clone());
                frame = frame.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(space.panel_padding)
                        .child(
                            Surface::new()
                                .variant(SurfaceVariant::Floating)
                                .padding(space.panel_padding)
                                .w_full()
                                .max_w(px(320.))
                                .gap(space.control_gap)
                                .child(
                                    v_flex()
                                        .w_full()
                                        .items_center()
                                        .gap(space.control_gap)
                                        .child(preparing_text)
                                        .child(
                                            div().w_full().child(
                                                Progress::new(SharedString::from(
                                                    "assemble-film-preview-progress",
                                                ))
                                                .small()
                                                .loading(false)
                                                .value(percent as f32)
                                                .accessibility_label(progress_label),
                                            ),
                                        )
                                        .child(
                                            action_button(
                                                "assemble-film-preview-cancel",
                                                true,
                                                cx,
                                            )
                                            .label(
                                                t!("assemble_film.action.cancel").to_string(),
                                            )
                                            .ghost()
                                            .with_size(ControlSize::Small)
                                            .on_click(cx.listener(
                                                |this, _, _, cx| this.stop_preview(cx),
                                            )),
                                        ),
                                ),
                        ),
                );
                Some(
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap(space.field_detail_gap)
                        .pb(space.control_gap)
                        .child(frame)
                        .into_any_element(),
                )
            }
            FilmPreviewState::Ready {
                timeline,
                player,
                current_index,
                ..
            } => {
                let clip_index = (*current_index).min(timeline.clips.len().saturating_sub(1));
                let clip = timeline.clips.get(clip_index)?;
                let caption_text = t!(
                    "assemble_film.preview.position",
                    index = count_display(clip_index + 1),
                    count = count_display(timeline.clips.len()),
                    title = clip.title.clone()
                )
                .to_string();
                let stale = !self.preview_selection_matches();
                let player_height =
                    preview_stage.media_height + preview_controls_height(&theme);
                let mut area = v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap(space.field_detail_gap)
                    .pb(space.control_gap)
                    .child(preview_frame(player_height).child(player.clone().into_any_element()))
                    .child(caption(caption_text, cx));
                if stale {
                    area = area.child(self.render_stale_banner(cx));
                }
                Some(area.into_any_element())
            }
            FilmPreviewState::Fallback(preview) => {
                let clip = preview.clips.get(preview.index)?;
                let caption_text = t!(
                    "assemble_film.preview.position",
                    index = count_display(preview.index + 1),
                    count = count_display(preview.clips.len()),
                    title = clip.title.clone()
                )
                .to_string();
                let stale = !self.preview_selection_matches();
                let stage_height = preview_stage.media_height + preview_controls_height(&theme);
                let player_area = match &preview.player {
                    Some(player) => player.clone().into_any_element(),
                    None => div()
                        .w_full()
                        .h(preview_stage.media_height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(frames.frame(
                            SharedString::from(format!(
                                "assemble-film-fallback-poster-{}",
                                clip.node_id
                            )),
                            studio_media_source(Some(&clip.visual_path)),
                            AssetType::Video,
                            MediaFit::Contain,
                            preview_stage.content,
                            false,
                            cx,
                        ))
                        .into_any_element(),
                };
                let mut area = v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap(space.field_detail_gap)
                    .pb(space.control_gap)
                    .child(preview_frame(stage_height).child(player_area))
                    .child(caption(caption_text, cx))
                    .child(
                        InlineAlert::new(
                            "assemble-film-preview-ffmpeg-fallback",
                            SharedString::from(
                                t!("assemble_film.preview.ffmpeg_fallback").into_owned(),
                            ),
                        )
                        .tone(StatusTone::Info)
                        .action(
                            action_button("assemble-film-preview-open-settings", true, cx)
                                .label(t!("shell.action.open_settings").to_string())
                                .outline()
                                .with_size(ControlSize::Small)
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(OpenSettings), cx);
                                }),
                        ),
                    );
                if stale {
                    area = area.child(self.render_stale_banner(cx));
                }
                Some(area.into_any_element())
            }
            FilmPreviewState::Error { error } => {
                let localized = localize_error(error);
                let mut alert = InlineAlert::new(
                    "assemble-film-preview-error",
                    SharedString::from(localized.message),
                )
                .tone(StatusTone::Danger)
                .action(
                    action_button("assemble-film-preview-retry", true, cx)
                        .label(t!("assemble_film.action.retry").to_string())
                        .outline()
                        .with_size(ControlSize::Small)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_preview(window, cx)
                        })),
                );
                if let Some(quote) = localized.external_quote {
                    alert = alert.detail(SharedString::from(quote));
                }
                Some(
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap(space.field_detail_gap)
                        .pb(space.control_gap)
                        .child(alert)
                        .into_any_element(),
                )
            }
        }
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
            let row = Row::new(SharedString::from(format!(
                "assemble-film-missing-{}",
                shot.node_id
            )))
            .multiline()
            .label(shot.title.clone())
            .with_size(ControlSize::Small)
            .trailing(
                typography(
                    div().whitespace_nowrap(),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                )
                .text_color(theme.colors.text.muted)
                .child(t!("assemble_film.missing.not_rendered")),
            );
            let actions = h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(space.control_gap)
                .pr(space.control_padding_x)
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
                    .outline()
                    .flex_shrink_0()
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
                    .flex_shrink_0()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AssembleFilmEvent::LocateNode(
                            locate_node_id.clone(),
                        ));
                    })),
                );
            rows = rows.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.field_detail_gap)
                    .child(row)
                    .child(actions),
            );
        }
        v_flex()
            .w_full()
            .gap(space.control_gap)
            .child(typography(
                div().child(
                    t!(
                        "assemble_film.missing.title",
                        count = count_display(timeline.missing_video.len())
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

    fn film_step(
        &self,
        id: String,
        subject: &str,
        label: String,
        enabled: bool,
        edit: impl Fn(&mut AssembleFilmState) -> bool + 'static,
        cx: &Context<Self>,
    ) -> ActionButton {
        let button = action_button_sized(
            SharedString::from(id),
            enabled,
            ControlSize::Small,
            cx,
        )
        .accessibility_label(format!("{subject} {label}"))
        .label(label)
        .outline()
        .flex_shrink_0()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.edit_film(&edit, cx);
        }));
        if enabled {
            button
        } else {
            button.tooltip(t!("assemble_film.trim.limit").to_string())
        }
    }

    fn render_gain(
        &self,
        id: &str,
        subject: &str,
        gain_tenths_db: i32,
        shift: impl Fn(&mut AssembleFilmState, i32) -> bool + Clone + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let step = |name: &str, label: String, delta: i32| {
            let shift = shift.clone();
            self.film_step(
                format!("{id}-gain-{name}"),
                subject,
                label,
                shifted_gain(gain_tenths_db, delta) != gain_tenths_db,
                move |state| shift(state, delta),
                cx,
            )
        };
        film_control_row(cx)
            .child(film_caption(
                t!("assemble_film.mix.volume").to_string(),
                false,
                cx,
            ))
            .child(step(
                "down",
                t!("assemble_film.mix.volume_down").to_string(),
                -GAIN_STEP_TENTHS_DB,
            ))
            .child(film_caption(decibels_display(gain_tenths_db), true, cx))
            .child(step(
                "up",
                t!("assemble_film.mix.volume_up").to_string(),
                GAIN_STEP_TENTHS_DB,
            ))
    }

    fn render_audio_clip(
        &self,
        clip: &FilmAudioClip,
        shots: &[(String, u64)],
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let id = format!("assemble-film-audio-{}", clip.id);
        let duration = clip
            .effective_duration_ms()
            .map(duration_from_milliseconds)
            .map(format::media_duration)
            .unwrap_or_else(|| t!("assemble_film.duration_unknown").to_string());
        let start_step = |name: &str, label: String, delta_ms: i64| {
            let clip_id = clip.id.clone();
            self.film_step(
                format!("{id}-start-{name}"),
                &clip.title,
                label,
                delta_ms > 0 || clip.start_ms > 0,
                move |state| state.shift_audio_start(&clip_id, delta_ms),
                cx,
            )
        };
        let panel = cx.weak_entity();
        let menu_clip_id = clip.id.clone();
        let menu_shots = shots.to_vec();
        let align = action_button_sized(
            SharedString::from(format!("{id}-align")),
            !shots.is_empty(),
            ControlSize::Small,
            cx,
        )
        .label(t!("assemble_film.mix.align_to_shot").to_string())
        .outline()
        .flex_shrink_0()
        .when(shots.is_empty(), |button| {
            button.tooltip(t!("assemble_film.disabled.no_selection").to_string())
        })
        .dropdown_menu(move |menu, _, cx| {
            menu_shots.iter().fold(menu, |menu, (title, start_ms)| {
                let panel = panel.clone();
                let clip_id = menu_clip_id.clone();
                let start_ms = *start_ms;
                menu.item(menu_item(title.clone(), true, cx).on_click(move |_, _, cx| {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.edit_film(|state| state.set_audio_start(&clip_id, start_ms), cx);
                        });
                    }
                }))
            })
        });
        let detach_clip_id = clip.id.clone();
        let remove_label = t!("assemble_film.mix.remove", title = clip.title.clone()).to_string();
        let gain_clip_id = clip.id.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(space.field_detail_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(space.control_gap)
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Control,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(clip.title.clone()),
                    )
                    .child(film_caption(duration, false, cx))
                    .child(
                        IconButton::new(
                            SharedString::from(format!("{id}-remove")),
                            concept(Concept::Close),
                            remove_label.clone(),
                        )
                        .with_size(ControlSize::Small)
                        .tooltip(remove_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_film(|state| state.detach_audio(&detach_clip_id), cx);
                        })),
                    ),
            )
            .child(
                film_control_row(cx)
                    .child(film_caption(
                        t!("assemble_film.mix.starts_at").to_string(),
                        false,
                        cx,
                    ))
                    .child(start_step(
                        "back-1s",
                        t!("assemble_film.mix.back_1s").to_string(),
                        -1_000,
                    ))
                    .child(start_step(
                        "back-100ms",
                        t!("assemble_film.trim.back_100ms").to_string(),
                        -100,
                    ))
                    .child(film_caption(
                        t!(
                            "assemble_film.trim.position",
                            milliseconds = milliseconds_display(clip.start_ms)
                        )
                        .to_string(),
                        true,
                        cx,
                    ))
                    .child(start_step(
                        "forward-100ms",
                        t!("assemble_film.trim.forward_100ms").to_string(),
                        100,
                    ))
                    .child(start_step(
                        "forward-1s",
                        t!("assemble_film.mix.forward_1s").to_string(),
                        1_000,
                    ))
                    .child(align),
            )
            .child(self.render_gain(
                &id,
                &clip.title,
                clip.gain_tenths_db,
                move |state, delta| state.shift_audio_gain(&gain_clip_id, delta),
                cx,
            ))
            .into_any_element()
    }

    fn render_audio_track(
        &self,
        track: FilmAudioTrack,
        shots: &[(String, u64)],
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let clips = self.state.document.tracks.clips(track);
        v_flex()
            .id(SharedString::from(format!(
                "assemble-film-track-{}",
                track.as_str()
            )))
            .w_full()
            .min_w_0()
            .gap(space.control_gap)
            .child(film_group_title(film_track_label(track), cx))
            .when(clips.is_empty(), |group| {
                group.child(film_caption(
                    t!("assemble_film.mix.track_empty").to_string(),
                    false,
                    cx,
                ))
            })
            .children(
                clips
                    .iter()
                    .map(|clip| self.render_audio_clip(clip, shots, cx)),
            )
            .into_any_element()
    }

    fn render_audio_sources(&self, cx: &Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(space.control_gap)
            .child(film_group_title(
                t!("assemble_film.mix.sources").to_string(),
                cx,
            ))
            .when(self.state.audio_sources.is_empty(), |group| {
                group.child(
                    typography(
                        div().w_full(),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(t!("assemble_film.mix.sources_empty").to_string()),
                )
            })
            .children(self.state.audio_sources.iter().map(|source| {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.field_detail_gap)
                    .child(
                        typography(
                            div().w_full().truncate(),
                            TypographyRole::Control,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(source.title.clone()),
                    )
                    .child(film_control_row(cx).children(FilmAudioTrack::ALL.map(|track| {
                        let label = film_track_label(track);
                        let attached = source.clone();
                        action_button_sized(
                            SharedString::from(format!(
                                "assemble-film-attach-{}-{}",
                                track.as_str(),
                                source.node_id
                            )),
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .accessibility_label(
                            t!(
                                "assemble_film.mix.attach",
                                title = source.title.clone(),
                                track = label.clone()
                            )
                            .to_string(),
                        )
                        .label(label)
                        .icon(concept(Concept::Add))
                        .outline()
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.attach_audio(track, &attached, cx);
                        }))
                    })))
            }))
            .into_any_element()
    }

    fn render_mix(&self, cx: &Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let tracks = &self.state.document.tracks;
        let mix = &self.state.document.mix;
        let shots = self.state.shot_starts();
        let source_label = t!("assemble_film.track.source").to_string();
        let loudness = LOUDNESS_TARGETS_TENTHS_LUFS.into_iter().fold(
            SegmentedControl::new(
                "assemble-film-loudness",
                mix.target_loudness_tenths_lufs,
            )
            .with_size(ControlSize::Small),
            |control, target| {
                let (name, label) = match target {
                    Some(target) => {
                        let lufs = format::integer(i64::from(target / 10));
                        (lufs.clone(), lufs)
                    }
                    None => (
                        "off".to_owned(),
                        t!("assemble_film.mix.loudness_off").to_string(),
                    ),
                };
                control.item(
                    SegmentedItem::text(target, label)
                        .id(SharedString::from(format!("assemble-film-loudness-{name}"))),
                )
            },
        );
        FormSection::new("assemble-film-mix")
            .title(t!("assemble_film.mix.title").to_string())
            .collapsible(true)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(film_group_title(source_label.clone(), cx))
                    .child(
                        SwitchField::new("assemble-film-source-muted", tracks.source_muted)
                            .label(t!("assemble_film.mix.mute_source").to_string())
                            .with_size(ControlSize::Small)
                            .on_change(cx.listener(|this, muted: &bool, _, cx| {
                                let muted = *muted;
                                this.edit_film(
                                    |state| {
                                        let stored = &mut state.document.tracks.source_muted;
                                        std::mem::replace(stored, muted) != muted
                                    },
                                    cx,
                                );
                            })),
                    )
                    .when(!tracks.source_muted, |group| {
                        group.child(self.render_gain(
                            "assemble-film-source",
                            &source_label,
                            tracks.source_gain_tenths_db,
                            AssembleFilmState::shift_source_gain,
                            cx,
                        ))
                    }),
            )
            .children(
                FilmAudioTrack::ALL
                    .into_iter()
                    .map(|track| self.render_audio_track(track, &shots, cx)),
            )
            .child(self.render_audio_sources(cx))
            .child(
                SwitchField::new("assemble-film-ducking", mix.bgm_ducking_enabled)
                    .label(t!("assemble_film.mix.ducking").to_string())
                    .description(t!("assemble_film.mix.ducking_description").to_string())
                    .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                        let enabled = *enabled;
                        this.edit_film(
                            |state| {
                                let stored = &mut state.document.mix.bgm_ducking_enabled;
                                std::mem::replace(stored, enabled) != enabled
                            },
                            cx,
                        );
                    })),
            )
            .child(
                SettingRow::new(t!("assemble_film.mix.loudness").to_string())
                    .description(t!("assemble_film.mix.loudness_description").to_string())
                    .divider(false)
                    .control(loudness.on_change(cx.listener(
                        |this, target: &Option<i32>, _, cx| {
                            let target = *target;
                            this.edit_film(
                                |state| {
                                    let stored =
                                        &mut state.document.mix.target_loudness_tenths_lufs;
                                    std::mem::replace(stored, target) != target
                                },
                                cx,
                            );
                        },
                    ))),
            )
            .child(
                SwitchField::new("assemble-film-burn-subtitles", mix.burn_subtitles)
                    .label(t!("assemble_film.mix.burn_subtitles").to_string())
                    .description(t!("assemble_film.mix.burn_subtitles_description").to_string())
                    .on_change(cx.listener(|this, burn: &bool, _, cx| {
                        let burn = *burn;
                        this.edit_film(
                            |state| {
                                let stored = &mut state.document.mix.burn_subtitles;
                                std::mem::replace(stored, burn) != burn
                            },
                            cx,
                        );
                    })),
            )
            .into_any_element()
    }

    fn render_film_load_error(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let FilmStorage::Failed { error, .. } = &self.film_storage else {
            return None;
        };
        let localized = localize_error(error);
        let mut alert = InlineAlert::new(
            "assemble-film-load-error",
            t!("assemble_film.load_failed").to_string(),
        )
        .title(localized.message)
        .tone(StatusTone::Danger)
        .action(
            action_button_sized("assemble-film-load-retry", true, ControlSize::Small, cx)
                .label(t!("assemble_film.action.retry").to_string())
                .outline()
                .on_click(cx.listener(|this, _, _, cx| this.retry_film_load(cx))),
        );
        if let Some(quote) = localized.external_quote {
            alert = alert.detail(SharedString::from(quote));
        }
        Some(alert.into_any_element())
    }
}

fn film_control_row(cx: &App) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .gap(cx.global::<AppTheme>().style.space.control_gap)
}

fn film_caption(text: String, emphasized: bool, cx: &App) -> Div {
    let colors = &cx.global::<AppTheme>().colors;
    typography(
        div().flex_shrink_0().whitespace_nowrap(),
        TypographyRole::Caption,
        ControlSize::Small,
        cx,
    )
    .text_color(if emphasized {
        colors.text.primary
    } else {
        colors.text.secondary
    })
    .child(text)
}

fn film_group_title(text: String, cx: &App) -> Div {
    typography(
        div().child(text),
        TypographyRole::Eyebrow,
        ControlSize::Small,
        cx,
    )
}

fn film_track_label(track: FilmAudioTrack) -> String {
    match track {
        FilmAudioTrack::Dialogue => t!("assemble_film.track.dialogue"),
        FilmAudioTrack::Sfx => t!("assemble_film.track.sfx"),
        _ => t!("assemble_film.track.bgm"),
    }
    .to_string()
}

fn decibels_display(tenths: i32) -> String {
    let sign = match tenths.signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    let magnitude = tenths.unsigned_abs();
    let value = if magnitude % 10 == 0 {
        format!("{sign}{}", magnitude / 10)
    } else {
        format!("{sign}{}.{}", magnitude / 10, magnitude % 10)
    };
    t!("assemble_film.mix.decibels", value = value).to_string()
}

pub(crate) fn subtitle_timing_label(subtitles: &GeneratedSubtitles) -> Option<(StatusTone, String)> {
    if subtitles.srt.is_empty() {
        return None;
    }
    Some(match subtitles.timing_source {
        SubtitleTimingSource::MeasuredAudio => (
            StatusTone::Success,
            t!("assemble_film.subtitle_timing.measured").to_string(),
        ),
        SubtitleTimingSource::EstimatedFromTextWeight => (
            StatusTone::Warning,
            t!("assemble_film.subtitle_timing.estimated").to_string(),
        ),
        _ => (
            StatusTone::Warning,
            t!(
                "assemble_film.subtitle_timing.mixed",
                measured = count_display(subtitles.measured_cue_count),
                estimated = count_display(subtitles.estimated_cue_count)
            )
            .to_string(),
        ),
    })
}

fn panel_width_probe(panel: WeakEntity<AssembleFilmPanel>, known: Option<Pixels>) -> AnyElement {
    container_query(move |size, window, cx| {
        if known != Some(size.width) {
            let width = size.width;
            if let Some(panel) = panel.upgrade() {
                window.defer(cx, move |_, cx| {
                    panel.update(cx, |panel, cx| {
                        if panel.measured_width != Some(width) {
                            panel.measured_width = Some(width);
                            cx.notify();
                        }
                    });
                });
            }
        }
        div()
    })
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h_0()
    .into_any_element()
}

fn duration_from_milliseconds(milliseconds: u64) -> Duration {
    Duration::new(
        milliseconds / 1000,
        ((milliseconds % 1000) * 1_000_000) as u32,
    )
}

fn milliseconds_display(milliseconds: u64) -> String {
    format::integer(i64::try_from(milliseconds).unwrap_or(i64::MAX))
}

fn trimmed_duration(clip: &FilmClip, full_duration: Option<Duration>) -> Option<Duration> {
    clip.effective_duration_ms()
        .map(duration_from_milliseconds)
        .or_else(|| {
            full_duration.map(|duration| {
                duration.saturating_sub(duration_from_milliseconds(clip.trim_start_ms))
            })
        })
}

fn preview_percent(progress: f32) -> u32 {
    if !progress.is_finite() {
        return 0;
    }
    (progress.clamp(0., 1.) * 100.).round().clamp(0., 100.) as u32
}

fn clip_index_for_position(clip_starts_ms: &[u64], position: Duration) -> usize {
    if clip_starts_ms.is_empty() {
        return 0;
    }
    let position_ms = u64::try_from(position.as_millis()).unwrap_or(u64::MAX);
    let index = clip_starts_ms.partition_point(|start| *start <= position_ms);
    index
        .saturating_sub(1)
        .min(clip_starts_ms.len().saturating_sub(1))
}

fn studio_media_source(path: Option<&str>) -> MediaSource {
    path.and_then(|path| {
        let path = WorkspacePath::parse(path).ok()?;
        (!path.as_str().is_empty()).then_some(MediaSource::ProjectFile(path))
    })
    .unwrap_or(MediaSource::Placeholder(MediaState::PosterUnavailable))
}

fn snapshot_preview_file(
    project_directory: &Path,
    timeline: &FilmTimeline,
) -> Option<FilmPreviewFile> {
    let first_clip = timeline.clips.first()?;
    let relative_path = WorkspacePath::parse(&first_clip.visual_path)
        .ok()
        .filter(|path| !path.as_str().is_empty())?;
    let mut clip_starts_ms = Vec::with_capacity(timeline.clips.len());
    let mut total_ms = 0u64;
    for clip in &timeline.clips {
        clip_starts_ms.push(total_ms);
        total_ms = total_ms.saturating_add(clip.effective_duration_ms().unwrap_or_default());
    }
    Some(FilmPreviewFile::new(
        project_directory.join(relative_path.as_str()),
        clip_starts_ms,
        total_ms,
    ))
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
        let width_probe = panel_width_probe(cx.weak_entity(), self.measured_width);
        let preview_available_width = self.measured_width.map_or_else(
            || (theme.style.layout.creative_studio_width - space.panel_padding * 2.).max(px(1.)),
            |width| width.max(px(1.)),
        );
        let secondary_text = theme.colors.text.secondary;
        let timeline = self.state.timeline.clone();
        let mut selected_clip_count = 0usize;
        let mut total_duration_ms = 0u64;
        for clip in self.state.trimmed_clips() {
            if !self.state.is_clip_selected(&clip.node_id) {
                continue;
            }
            selected_clip_count += 1;
            let full_duration = self.clip_duration(
                &frames,
                &clip.node_id,
                &clip.visual_path,
                clip.duration_ms,
                cx,
            );
            if let Some(duration) = trimmed_duration(&clip, full_duration) {
                total_duration_ms = total_duration_ms.saturating_add(duration.as_millis() as u64);
            }
        }
        let summary = t!(
            "assemble_film.summary",
            clips = count_display(selected_clip_count),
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
        let preview_warning_count = usize::from(
            timeline
                .as_ref()
                .is_some_and(|timeline| !timeline.missing_video.is_empty()),
        ) + match self.preview.as_ref() {
            None => 0,
            Some(FilmPreviewState::Preparing { .. }) => 0,
            Some(FilmPreviewState::Ready { .. }) => usize::from(!self.preview_selection_matches()),
            Some(FilmPreviewState::Fallback(_)) => {
                1 + usize::from(!self.preview_selection_matches())
            }
            Some(FilmPreviewState::Error { .. }) => 0,
        };
        let preview_aspect = timeline.as_ref().map_or(ASSEMBLE_MEDIA_ASPECT, |timeline| {
            timeline_aspect_ratio(timeline.width, timeline.height)
        });
        let preview_max_height =
            preview_max_media_height(window.viewport_size().height, preview_warning_count);
        let preview_stage =
            fit_preview_stage(preview_available_width, preview_max_height, preview_aspect);
        let preview_area = self.render_preview(&frames, preview_stage, cx);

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
                let mut region = ScrollRegion::new("assemble-film-scroll")
                    .scroll_handle(self.clip_scroll.clone())
                    .scrollbar(true);
                let rows = self.render_clips(timeline, &frames, cx);
                let row_count = rows.len();
                for (index, row) in rows.into_iter().enumerate() {
                    let wrapper = div().w_full().child(row);
                    let wrapper = if index + 1 < row_count || !timeline.missing_video.is_empty() {
                        wrapper.pb(space.control_gap)
                    } else {
                        wrapper
                    };
                    region = region.child(wrapper);
                }
                if !timeline.missing_video.is_empty() {
                    region = region.child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .padding(space.control_gap)
                            .child(self.render_missing_video(timeline, cx)),
                    );
                }
                if !timeline.clips.is_empty() {
                    region = region.child(
                        div()
                            .w_full()
                            .pt(space.control_gap)
                            .child(self.render_mix(cx)),
                    );
                }
                region.into_any_element()
            }
        };

        let preview_label = if previewing {
            t!("assemble_film.action.stop_preview").to_string()
        } else {
            t!("assemble_film.action.preview").to_string()
        };
        let preview_enabled = has_selection || previewing;
        let preview_button = action_button("assemble-film-preview", preview_enabled, cx)
            .label(preview_label)
            .outline()
            .flex_shrink_0()
            .with_size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_preview(window, cx);
            }));
        let preview_button = match disabled_tooltip.as_ref().filter(|_| !preview_enabled) {
            Some(tooltip) => preview_button.tooltip(tooltip.clone()),
            None => preview_button,
        };
        let subtitles_button = action_button("assemble-film-subtitles", has_selection, cx)
            .label(t!("assemble_film.action.export_subtitles").to_string())
            .outline()
            .flex_shrink_0()
            .with_size(ControlSize::Small)
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(AssembleFilmEvent::ExportSubtitles);
            }));
        let subtitles_button = match disabled_tooltip.clone() {
            Some(tooltip) => subtitles_button.tooltip(tooltip),
            None => subtitles_button,
        };
        let generate_button = action_button(
            "assemble-film-render",
            has_selection && !rendering,
            cx,
        )
        .label(t!("assemble_film.action.generate").to_string())
        .primary()
        .loading(rendering)
        .flex_shrink_0()
        .with_size(ControlSize::Small)
        .on_click(cx.listener(|_, _, _, cx| {
            cx.emit(AssembleFilmEvent::StartRender);
        }));
        let generate_button = match disabled_tooltip {
            Some(tooltip) => generate_button.tooltip(tooltip),
            None => generate_button,
        };

        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .child(width_probe)
            .child(frames.commit())
            .child(self.render_header(summary, cx))
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .when_some(self.render_film_load_error(cx), |area, alert| area.child(alert))
                    .when_some(preview_area, |area, preview| area.child(preview))
                    .child(div().flex_1().min_h_0().child(body)),
            )
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap(space.control_gap)
                    .pt(space.control_gap)
                    .border_t(border_width)
                    .border_color(border_color)
                    .when(rendering, |footer| {
                        let progress_label = SharedString::from(
                            t!("assemble_film.render.rendering").into_owned(),
                        );
                        footer.child(
                            h_flex()
                                .id("assemble-film-render-status")
                                .test_support()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(space.control_gap)
                                .child(
                                    typography(
                                        div().flex_shrink_0().whitespace_nowrap(),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )
                                    .text_color(secondary_text)
                                    .child(progress_label.clone()),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Progress::new(SharedString::from(
                                            "assemble-film-render-progress",
                                        ))
                                        .small()
                                        .loading(true)
                                        .accessibility_label(progress_label),
                                    ),
                                ),
                        )
                    })
                    .when_some(
                        self.subtitles.as_ref().and_then(subtitle_timing_label),
                        |footer, (tone, label)| {
                            footer.child(
                                StatusBadge::new(tone, label).id("assemble-film-subtitle-timing"),
                            )
                        },
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(space.control_gap)
                            .when(rendering, |row| {
                                row.child(
                                    action_button("assemble-film-cancel", true, cx)
                                        .label(t!("shell.action.cancel").to_string())
                                        .ghost()
                                        .flex_shrink_0()
                                        .with_size(ControlSize::Small)
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.emit(AssembleFilmEvent::CancelRender);
                                        })),
                                )
                            })
                            .child(preview_button)
                            .child(subtitles_button)
                            .child(generate_button),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use gpui_kit::px;
    use project_model::{FilmClip, FilmTimeline};

    use super::{
        ASSEMBLE_MEDIA_ASPECT, clip_index_for_position, decibels_display, fit_preview_stage,
        preview_max_media_height, preview_percent, snapshot_preview_file, studio_media_source,
        timeline_aspect_ratio,
    };
    use crate::design::media::frame::{MediaSource, MediaState};

    #[test]
    fn snapshot_preview_file_uses_fixture_clip_paths_and_starts() {
        let timeline = FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: vec![
                FilmClip {
                    order: 0,
                    node_id: "shot_a".to_owned(),
                    title: "Shot A".to_owned(),
                    visual_path: "media/outputs/shot-a.mp4".to_owned(),
                    duration_ms: Some(4_200),
                    ..Default::default()
                },
                FilmClip {
                    order: 1,
                    node_id: "shot_b".to_owned(),
                    title: "Shot B".to_owned(),
                    visual_path: "media/outputs/shot-b.mp4".to_owned(),
                    duration_ms: Some(3_600),
                    ..Default::default()
                },
            ],
            missing_video: Vec::new(),
            total_duration_ms: 7_800,
        };
        let file = snapshot_preview_file(Path::new("/tmp/openflow-semantic-sample"), &timeline)
            .expect("snapshot preview file");
        assert_eq!(
            file.path,
            Path::new("/tmp/openflow-semantic-sample/media/outputs/shot-a.mp4")
        );
        assert_eq!(file.clip_starts_ms, vec![0, 4_200]);
        assert_eq!(file.total_ms, 7_800);
        let mut invalid = timeline.clone();
        invalid.clips[0].visual_path = "../private.mp4".to_owned();
        assert!(snapshot_preview_file(Path::new("/tmp"), &invalid).is_none());
        let mut empty = timeline;
        empty.clips.clear();
        assert!(snapshot_preview_file(Path::new("/tmp"), &empty).is_none());
    }

    #[test]
    fn timeline_aspect_ratio_uses_timeline_dimensions_with_landscape_fallback() {
        assert!((timeline_aspect_ratio(1920, 1080) - 16. / 9.).abs() < 1e-4);
        assert!((timeline_aspect_ratio(1080, 1920) - 9. / 16.).abs() < 1e-4);
        assert!((timeline_aspect_ratio(0, 1080) - ASSEMBLE_MEDIA_ASPECT).abs() < f32::EPSILON);
        assert!((timeline_aspect_ratio(1920, 0) - ASSEMBLE_MEDIA_ASPECT).abs() < f32::EPSILON);
    }

    #[test]
    fn preview_stage_fits_proportionally_inside_available_space() {
        let landscape = fit_preview_stage(px(428.), px(200.), 16. / 9.);
        assert_eq!(landscape.media_height, px(200.));
        assert!((landscape.content.width / landscape.content.height - 16. / 9.).abs() < 1e-4);
        assert!(landscape.content.width <= px(428.));
        let full = fit_preview_stage(px(428.), px(260.), 16. / 9.);
        assert!((full.content.width.as_f32() - 428.).abs() < 0.01);
        assert!((full.content.width / full.content.height - 16. / 9.).abs() < 1e-4);
        let portrait = fit_preview_stage(px(428.), px(200.), 9. / 16.);
        assert_eq!(portrait.media_height, px(200.));
        assert!((portrait.content.width / portrait.content.height - 9. / 16.).abs() < 1e-4);
        assert!(portrait.content.width <= px(428.));
        let wide = fit_preview_stage(px(428.), px(300.), 2.39);
        assert!((wide.content.width.as_f32() - 428.).abs() < 0.01);
        assert!(wide.media_height <= px(300.));
        let narrow = fit_preview_stage(px(276.), px(200.), 16. / 9.);
        assert!((narrow.content.width.as_f32() - 276.).abs() < 0.01);
        assert!(narrow.media_height <= px(200.));
    }

    #[test]
    fn preview_cap_shrinks_for_short_window_warnings_only() {
        assert_eq!(
            preview_max_media_height(px(800.), 0),
            preview_max_media_height(px(800.), 2)
        );
        let none = preview_max_media_height(px(700.), 0);
        let one = preview_max_media_height(px(700.), 1);
        let two = preview_max_media_height(px(700.), 2);
        assert!(two < one && one < none);
        assert!(two >= px(96.));
    }

    #[test]
    fn clip_index_from_position_matches_clip_boundaries() {
        let starts = [0, 3000, 5000];
        assert_eq!(clip_index_for_position(&starts, Duration::ZERO), 0);
        assert_eq!(
            clip_index_for_position(&starts, Duration::from_millis(2999)),
            0
        );
        assert_eq!(
            clip_index_for_position(&starts, Duration::from_millis(3000)),
            1
        );
        assert_eq!(
            clip_index_for_position(&starts, Duration::from_millis(4999)),
            1
        );
        assert_eq!(
            clip_index_for_position(&starts, Duration::from_millis(5000)),
            2
        );
        assert_eq!(
            clip_index_for_position(&starts, Duration::from_secs(60)),
            2
        );
        assert_eq!(clip_index_for_position(&[], Duration::from_secs(2)), 0);
    }

    #[test]
    fn decibels_keep_their_sign_and_a_single_decimal() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        for (tenths, expected) in [(0, "0 dB"), (30, "+3 dB"), (-65, "−6.5 dB"), (-5, "−0.5 dB")] {
            assert_eq!(decibels_display(tenths), expected);
        }
    }

    #[test]
    fn preview_percent_rounds_and_clamps_progress() {
        assert_eq!(preview_percent(0.42), 42);
        assert_eq!(preview_percent(1.5), 100);
        assert_eq!(preview_percent(-0.5), 0);
        assert_eq!(preview_percent(f32::NAN), 0);
    }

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
