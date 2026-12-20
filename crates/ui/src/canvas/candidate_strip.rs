use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::Size as GeometrySize;
use gpui_kit::base::{ElementExt as _, Selectable as _, h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, Size as ComponentSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::{ExtractionService, semantic_thumbnail_presentation};
use crate::design::media::frame::{
    MediaBadge, MediaFit, MediaFrame, MediaItem, MediaSource, MediaState,
};
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult, ViewerOrigin};
use crate::design::toast::Toast;
use crate::i18n::localize_count;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::design::{
    HorizontalScroller, IconButton, IconButtonVariant, SelectTrigger, StatusBadge, StatusDot,
    StatusTone, Surface, SurfaceVariant, action_button_sized, check_menu_item, diagnostic_message,
    typography,
};
use crate::state::{AppState, AppStateEvent};

const DAY_MILLISECONDS: i64 = 86_400_000;
const CANDIDATE_THUMBNAIL_CACHE_BYTES: usize = 48 << 20;
const COMPACT_CARD_WIDTH_FACTOR: f32 = 2.0;
const COMPACT_THUMBNAIL_WIDTH_UNITS: f32 = 3.0;
const COMPACT_THUMBNAIL_HEIGHT_UNITS: f32 = 1.5;
const COMPACT_VIEWPORT_HEIGHT_THUMBNAILS: f32 = 8.0;

fn compact_candidate_layout(
    viewport_height: Pixels,
    available_width: Option<Pixels>,
    theme: &AppTheme,
) -> bool {
    available_width.is_none_or(|width| width >= candidate_card_width(theme, true))
        && viewport_height
            < theme.style.layout.candidate_thumbnail_height * COMPACT_VIEWPORT_HEIGHT_THUMBNAILS
}

fn candidate_card_width(theme: &AppTheme, compact: bool) -> Pixels {
    if compact {
        theme.style.layout.candidate_card_width * COMPACT_CARD_WIDTH_FACTOR
    } else {
        theme.style.layout.candidate_card_width
    }
}

fn candidate_card_padding(theme: &AppTheme, compact: bool) -> Pixels {
    if compact {
        theme.style.space.control_gap * 0.5
    } else {
        theme.style.space.panel_padding
    }
}

fn candidate_thumbnail_size(theme: &AppTheme, compact: bool) -> GeometrySize<Pixels> {
    if compact {
        GeometrySize {
            width: theme.style.space.control_height * COMPACT_THUMBNAIL_WIDTH_UNITS,
            height: theme.style.space.control_height * COMPACT_THUMBNAIL_HEIGHT_UNITS,
        }
    } else {
        GeometrySize {
            width: (theme.style.layout.candidate_card_width
                - theme.style.space.panel_padding * 2.
                - theme.style.border.width * 2.)
                .max(Pixels::ZERO),
            height: theme.style.layout.candidate_thumbnail_height,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CandidateStripPhase {
    #[default]
    Idle,
    Running,
    AwaitingVerification,
    AwaitingChoice,
    Failed {
        retryable: bool,
    },
}

impl CandidateStripPhase {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Idle => "node.candidate.state.idle",
            Self::Running => "node.candidate.state.running",
            Self::AwaitingVerification => "node.candidate.state.verifying",
            Self::AwaitingChoice => "node.candidate.state.choosing",
            Self::Failed { retryable: true } => "node.candidate.state.failed_retryable",
            Self::Failed { retryable: false } => "node.candidate.state.failed",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Idle => StatusTone::Neutral,
            Self::Running => StatusTone::Running,
            Self::AwaitingVerification | Self::AwaitingChoice => StatusTone::Warning,
            Self::Failed { .. } => StatusTone::Danger,
        }
    }
}

fn candidate_strip_phase(generating: bool, has_candidates: bool) -> CandidateStripPhase {
    if generating {
        CandidateStripPhase::Running
    } else if has_candidates {
        CandidateStripPhase::AwaitingChoice
    } else {
        CandidateStripPhase::Idle
    }
}

pub fn remaining_days(expires_at_milliseconds: i64, now_milliseconds: i64) -> i64 {
    let remaining = expires_at_milliseconds.saturating_sub(now_milliseconds);
    if remaining <= 0 {
        return 0;
    }
    remaining
        .saturating_add(DAY_MILLISECONDS - 1)
        .saturating_div(DAY_MILLISECONDS)
}

pub fn now_milliseconds() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn preview_label(preview: &app::CandidateTakePreview) -> SharedString {
    match preview {
        app::CandidateTakePreview::Media {
            media_type,
            mime_type,
            size_bytes,
            width,
            height,
            duration_milliseconds,
        } => {
            let kind = match media_type {
                app::MediaType::Image => t!("node.candidate.media.image"),
                app::MediaType::Video => t!("node.candidate.media.video"),
                app::MediaType::Audio => t!("node.candidate.media.audio"),
                _ => t!("node.candidate.media.other"),
            };
            let dimensions = width.zip(*height).map(|(width, height)| {
                t!(
                    "node.candidate.dimensions",
                    size = crate::format::dimensions(width, height)
                )
                .into_owned()
            });
            let length_label = duration_milliseconds.map(|milliseconds| {
                let seconds = milliseconds / 1000;
                let nanoseconds = ((milliseconds % 1000) * 1_000_000) as u32;
                t!(
                    "node.candidate.duration",
                    length = crate::format::media_duration(std::time::Duration::new(
                        seconds,
                        nanoseconds
                    ))
                )
                .into_owned()
            });
            let details = [
                Some(mime_type.to_uppercase()),
                dimensions,
                length_label,
                Some(crate::format::size(*size_bytes)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            SharedString::from(
                t!(
                    "node.candidate.preview",
                    kind = kind.into_owned(),
                    details = details
                )
                .into_owned(),
            )
        }
        app::CandidateTakePreview::Text { excerpt, .. } => SharedString::from(excerpt.clone()),
        _ => t!("node.candidate.media.other").into_owned().into(),
    }
}

fn candidate_error_text(error: &app::AppError) -> SharedString {
    let code = error.code().as_str();
    if code.starts_with("project_model.") {
        SharedString::from(diagnostic_message(code))
    } else {
        SharedString::from(crate::i18n::localize_error(error).message)
    }
}

pub fn candidate_cost(take: &app::CandidateTake) -> Option<SharedString> {
    take.cost()
        .map(|cost| SharedString::from(cost.price().to_owned()))
}

pub fn candidate_time(take: &app::CandidateTake, now: i64) -> SharedString {
    SharedString::from(crate::format::date_time(
        take.created_at_milliseconds(),
        now.max(0) as u64,
    ))
}

pub fn candidate_trash_days(take: &app::CandidateTake, now: i64) -> Option<i64> {
    take.trash_expires_at_milliseconds()
        .map(|expires| remaining_days(expires, now))
}

fn candidate_spec_label(preview: &app::CandidateTakePreview) -> SharedString {
    match preview {
        app::CandidateTakePreview::Media {
            mime_type,
            size_bytes,
            width,
            height,
            duration_milliseconds,
            ..
        } => {
            let format = mime_type
                .rsplit('/')
                .next()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(mime_type)
                .to_uppercase();
            let format = (!format.is_empty()).then_some(format);
            let dimensions = width
                .zip(*height)
                .map(|(width, height)| crate::format::dimensions(width, height));
            let length = duration_milliseconds.map(|milliseconds| {
                let seconds = milliseconds / 1000;
                let nanoseconds = ((milliseconds % 1000) * 1_000_000) as u32;
                crate::format::media_duration(std::time::Duration::new(seconds, nanoseconds))
            });
            let parts = [
                format,
                dimensions,
                length,
                Some(crate::format::size(*size_bytes)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
            SharedString::from(parts.join(" · "))
        }
        _ => preview_label(preview),
    }
}

#[derive(Clone, Debug)]
struct CandidateMediaSource {
    asset_type: app::AssetType,
    source: MediaSource,
}

impl CandidateMediaSource {
    fn is_previewable(&self) -> bool {
        matches!(&self.source, MediaSource::ProjectFile(_))
    }
}

fn candidate_asset_type(media_type: app::MediaType) -> app::AssetType {
    match media_type {
        app::MediaType::Image => app::AssetType::Image,
        app::MediaType::Video => app::AssetType::Video,
        app::MediaType::Audio => app::AssetType::Audio,
        _ => app::AssetType::Other,
    }
}

fn candidate_media_source(
    preview: &app::CandidateTakePreview,
    media_path: Option<&str>,
) -> Option<CandidateMediaSource> {
    let app::CandidateTakePreview::Media { media_type, .. } = preview else {
        return None;
    };
    let source = media_path
        .and_then(|path| app::WorkspacePath::parse(path).ok())
        .map(MediaSource::ProjectFile)
        .unwrap_or(MediaSource::Placeholder(MediaState::Missing));
    Some(CandidateMediaSource {
        asset_type: candidate_asset_type(*media_type),
        source,
    })
}

#[derive(Clone, Debug)]
struct PreviewImage {
    candidate_index: usize,
    item: MediaItem,
}

#[derive(Clone)]
struct CandidateVideoThumbnail {
    presentation: Option<ThumbnailPresentation>,
    duration: Option<Duration>,
    failed: bool,
}

fn candidate_video_thumbnail(
    extraction: &ExtractionService,
    item: &MediaItem,
) -> CandidateVideoThumbnail {
    CandidateVideoThumbnail {
        presentation: extraction.poster(item).as_ref().map(frame_presentation),
        duration: extraction.duration(item),
        failed: extraction.poster_failed(item),
    }
}

struct PreviewTarget {
    items: Vec<MediaItem>,
    index: usize,
    item_id: ElementId,
}

fn media_item_element_id(node: &app::SymbolId, take_id: &app::CandidateTakeId) -> ElementId {
    ElementId::Name(format!("candidate-media-{}-{take_id}", node.as_str()).into())
}

fn preview_candidate_label(take: &app::CandidateTake, now: i64) -> SharedString {
    SharedString::from(format!(
        "{} · {}",
        candidate_time(take, now),
        candidate_spec_label(take.preview())
    ))
}

fn preview_media(
    node: &app::SymbolId,
    candidate_index: usize,
    take_id: &app::CandidateTakeId,
    preview: &app::CandidateTakePreview,
    media_path: Option<&str>,
    label: SharedString,
    asset_type: app::AssetType,
) -> Option<PreviewImage> {
    let media = candidate_media_source(preview, media_path)?;
    if media.asset_type != asset_type || !media.is_previewable() {
        return None;
    }
    let item = MediaItem::new(
        media_item_element_id(node, take_id),
        label,
        media.asset_type,
        media.source,
    );
    Some(PreviewImage {
        candidate_index,
        item,
    })
}

fn preview_image(
    node: &app::SymbolId,
    candidate_index: usize,
    take_id: &app::CandidateTakeId,
    preview: &app::CandidateTakePreview,
    media_path: Option<&str>,
    label: SharedString,
) -> Option<PreviewImage> {
    preview_media(
        node,
        candidate_index,
        take_id,
        preview,
        media_path,
        label,
        app::AssetType::Image,
    )
}

fn preview_images(
    candidates: &[app::CandidateTake],
    node: &app::SymbolId,
    now: i64,
) -> Vec<PreviewImage> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, take)| {
            preview_image(
                node,
                index,
                take.id(),
                take.preview(),
                take.media_path(),
                preview_candidate_label(take, now),
            )
        })
        .collect()
}

fn preview_videos(
    candidates: &[app::CandidateTake],
    node: &app::SymbolId,
    now: i64,
) -> Vec<PreviewImage> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, take)| {
            preview_media(
                node,
                index,
                take.id(),
                take.preview(),
                take.media_path(),
                preview_candidate_label(take, now),
                app::AssetType::Video,
            )
        })
        .collect()
}

fn request_video_posters(
    extraction: &mut ExtractionService,
    owner: &SharedString,
    items: &[MediaItem],
    cx: &mut Context<ExtractionService>,
) {
    extraction.set_active(
        owner.clone(),
        items.iter().map(|item| item.id().clone()).collect(),
        cx,
    );
    extraction.request_items(items, cx);
}

fn preview_media_item(
    node: &app::SymbolId,
    take: &app::CandidateTake,
    now: i64,
) -> Option<MediaItem> {
    let media = candidate_media_source(take.preview(), take.media_path())?;
    if !media.is_previewable() {
        return None;
    }
    Some(MediaItem::new(
        media_item_element_id(node, take.id()),
        preview_candidate_label(take, now),
        media.asset_type,
        media.source,
    ))
}

fn selected_preview_index(
    images: &[PreviewImage],
    selected_candidate_index: usize,
) -> Option<usize> {
    images
        .iter()
        .position(|image| image.candidate_index == selected_candidate_index)
}

fn preview_target(
    images: Vec<PreviewImage>,
    selected_candidate_index: usize,
) -> Option<PreviewTarget> {
    let index = selected_preview_index(&images, selected_candidate_index)?;
    let item_id = images.get(index)?.item.id().clone();
    let items = images.into_iter().map(|image| image.item).collect();
    Some(PreviewTarget {
        items,
        index,
        item_id,
    })
}

fn compare_pair_indices(
    images: &[PreviewImage],
    selected_candidate_index: usize,
) -> Option<(usize, usize)> {
    if images.len() < 2 {
        return None;
    }
    let selected = selected_preview_index(images, selected_candidate_index).unwrap_or(0);
    if selected + 1 < images.len() {
        Some((selected, selected + 1))
    } else if selected > 0 {
        Some((selected, selected - 1))
    } else {
        None
    }
}

fn candidate_metadata(
    cost: Option<SharedString>,
    days: Option<i64>,
    adopted: bool,
    theme: &AppTheme,
    cx: &App,
) -> AnyElement {
    h_flex()
        .min_w_0()
        .items_center()
        .flex_wrap()
        .gap(theme.style.space.control_gap)
        .when(adopted, |row| {
            row.child(StatusBadge::new(
                StatusTone::Success,
                t!("node.run_bar.outcome.adopted"),
            ))
        })
        .when_some(cost, |row, cost| {
            row.child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(cost),
            )
        })
        .when_some(days, |row, days| {
            let label = if days == 1 {
                t!("node.candidate.trash_days_one").into_owned()
            } else {
                t!(
                    "node.candidate.trash_days",
                    days = crate::format::integer(days)
                )
                .into_owned()
            };
            row.child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(label),
            )
        })
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "the thumbnail receives its candidate identity, media source, presentation, video poster, frame and interaction inputs"
)]
fn candidate_thumbnail(
    node: &app::SymbolId,
    take_id: &app::CandidateTakeId,
    preview: &app::CandidateTakePreview,
    media_path: Option<&str>,
    presentation: Option<ThumbnailPresentation>,
    video: Option<CandidateVideoThumbnail>,
    frame_size: GeometrySize<Pixels>,
    theme: &AppTheme,
    previewable: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let media = candidate_media_source(preview, media_path)?;
    let frame_id = ElementId::Name(format!("candidate-frame-{}-{take_id}", node.as_str()).into());
    let preview_id =
        ElementId::Name(format!("candidate-preview-{}-{take_id}", node.as_str()).into());
    let tooltip_label = SharedString::from(t!("node.candidate.open_preview").into_owned());
    let focus_ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.sunken);
    let video_active = previewable && media.asset_type == app::AssetType::Video;
    let video_presentation = if video_active {
        video.as_ref().and_then(|video| video.presentation.clone())
    } else {
        None
    };
    let video_failed = video_active && video.as_ref().is_none_or(|video| video.failed);
    let video_loading = video_active && !video_failed && video_presentation.is_none();
    let duration = video
        .as_ref()
        .and_then(|video| video.duration)
        .filter(|_| !video_failed);
    let show_play = video_active && !video_failed;
    let presentation = if media.asset_type == app::AssetType::Video {
        video_presentation
    } else {
        presentation
    };
    let frame = MediaFrame::new(frame_id, media.source)
        .asset_type(media.asset_type)
        .fit(MediaFit::Contain)
        .corner_radius(theme.style.radius.sm)
        .paint_size(Some(frame_size))
        .fill_container()
        .when(
            previewable
                && media.asset_type != app::AssetType::Image
                && media.asset_type != app::AssetType::Video,
            |frame| frame.state(MediaState::PosterUnavailable),
        )
        .when(video_failed, |frame| {
            frame.state(MediaState::PosterUnavailable)
        })
        .when(video_loading, |frame| {
            frame
                .state(MediaState::Loading)
                .show_state_icon(false)
                .show_state_copy(false)
        })
        .when_some(presentation, MediaFrame::presentation)
        .when_some(duration, |frame, duration| {
            frame.badge(MediaBadge::Duration(duration))
        });
    let play_overlay = show_play.then(|| {
        div()
            .id(ElementId::Name(
                format!("candidate-video-play-{}-{take_id}", node.as_str()).into(),
            ))
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded(theme.style.radius.full)
                    .bg(theme.colors.surface.node.opacity(0.84))
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.default)
                    .child(
                        Icon::new(concept(Concept::Run))
                            .size(px(16.))
                            .text_color(theme.colors.text.primary),
                    ),
            )
            .into_any_element()
    });
    let on_click = Rc::new(on_click);
    let click_handler = on_click.clone();
    let key_click_handler = on_click;
    let trigger = div()
        .id(preview_id)
        .test_support()
        .relative()
        .w_full()
        .h(frame_size.height)
        .rounded(theme.style.radius.sm)
        .cursor_default()
        .when(previewable, move |trigger| {
            let tooltip_copy = tooltip_label.clone();
            trigger
                .role(Role::Button)
                .tab_index(0)
                .aria_label(tooltip_label.clone())
                .focus_visible(move |style| style.shadow(focus_ring))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    click_handler.as_ref()(event, window, cx);
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        key_click_handler.as_ref()(&ClickEvent::default(), window, cx);
                    }
                })
                .tooltip(move |window, cx| Tooltip::new(tooltip_copy.clone()).build(window, cx))
        })
        .child(frame)
        .when_some(play_overlay, |trigger, overlay| trigger.child(overlay));
    Some(trigger.into_any_element())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendedEntityTarget {
    pub entity: app::SymbolId,
    pub variant: app::SymbolId,
    pub display_label: String,
    pub placement: app::EntityMediaPlacement,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScratchNewVariantTarget {
    pub(crate) variant: app::SymbolId,
    pub(crate) name: String,
    pub(crate) display_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScratchEntityTarget {
    pub(crate) entity: app::SymbolId,
    pub(crate) variant: app::SymbolId,
    pub(crate) display_label: String,
    pub(crate) new_variant: Option<ScratchNewVariantTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CandidateEntityTarget {
    entity: app::SymbolId,
    variant: app::SymbolId,
    display_label: String,
    placement: app::EntityMediaPlacement,
    new_variant_name: Option<String>,
}

impl From<RecommendedEntityTarget> for CandidateEntityTarget {
    fn from(target: RecommendedEntityTarget) -> Self {
        Self {
            entity: target.entity,
            variant: target.variant,
            display_label: target.display_label,
            placement: target.placement,
            new_variant_name: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PendingCandidateAction {
    SaveToEntity(CandidateEntityTarget),
    AdoptAndSave(CandidateEntityTarget),
}

pub struct CandidateStrip {
    app_state: Entity<AppState>,
    node: app::SymbolId,
    node_key: app::NodeKey,
    candidates: Vec<app::CandidateTake>,
    selected: usize,
    phase: CandidateStripPhase,
    refresh_generation: u64,
    loading: bool,
    adopting: bool,
    discarding: bool,
    departing: Vec<app::CandidateTakeId>,
    open_trash: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    source_entity_hint: Option<(app::SymbolId, app::SymbolId)>,
    scratch_entity_target: Option<ScratchEntityTarget>,
    last_adopted: Option<app::CandidateTakeId>,
    focus_handle: FocusHandle,
    error: Option<SharedString>,
    measured_width: Rc<Cell<Option<Pixels>>>,
    thumbnail_cache: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    extraction_owner: SharedString,
    _subscription: Subscription,
    _observed: Subscription,
    _thumbnail_observed: Subscription,
    _extraction_observed: Subscription,
    _extraction_release: Subscription,
}

impl CandidateStrip {
    pub fn new(app_state: Entity<AppState>, node_key: app::NodeKey, cx: &mut Context<Self>) -> Self {
        let node = node_key.id().clone();
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(event, AppStateEvent::TasksUpdated) {
                this.sync_from_state(cx);
            }
        });
        let observed = cx.observe(&app_state, |this, _, cx| {
            this.sync_from_state(cx);
        });
        let handle = app_state.read(cx).handle().clone();
        let thumbnail_cache = cx.new(|cx| {
            ThumbnailCache::new(handle.clone(), CANDIDATE_THUMBNAIL_CACHE_BYTES, cx)
        });
        let thumbnail_observed = cx.observe(&thumbnail_cache, |_, _, cx| cx.notify());
        let extraction = ExtractionService::ensure(cx, Some(handle));
        let extraction_observed = cx.observe(&extraction, |_, _, cx| cx.notify());
        let extraction_owner = SharedString::from(format!(
            "candidate-strip-{:x}",
            cx.entity_id().as_u64()
        ));
        let release_extraction = extraction.downgrade();
        let release_owner = extraction_owner.clone();
        let extraction_release = cx.on_release(move |_strip, cx| {
            if let Err(error) = release_extraction.update(cx, |service, cx| {
                service.set_active(release_owner.clone(), Vec::new(), cx);
            }) {
                logging::debug!(
                    reason = %error,
                    "candidate strip extraction owner release skipped"
                );
            }
        });
        let focus_handle = cx.focus_handle().tab_stop(true);
        let mut strip = Self {
            app_state,
            node,
            node_key,
            candidates: Vec::new(),
            selected: 0,
            phase: CandidateStripPhase::Idle,
            refresh_generation: 0,
            loading: false,
            adopting: false,
            discarding: false,
            departing: Vec::new(),
            open_trash: None,
            source_entity_hint: None,
            scratch_entity_target: None,
            last_adopted: None,
            focus_handle,
            error: None,
            measured_width: Rc::new(Cell::new(None)),
            thumbnail_cache,
            extraction,
            extraction_owner,
            _subscription: subscription,
            _observed: observed,
            _thumbnail_observed: thumbnail_observed,
            _extraction_observed: extraction_observed,
            _extraction_release: extraction_release,
        };
        strip.sync_from_state(cx);
        strip.refresh(cx);
        strip
    }

    pub fn node(&self) -> &app::SymbolId {
        &self.node
    }

    pub fn phase(&self) -> CandidateStripPhase {
        self.phase
    }

    pub fn candidates(&self) -> &[app::CandidateTake] {
        &self.candidates
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_candidate(&self) -> Option<&app::CandidateTake> {
        self.candidates.get(self.selected)
    }

    pub fn last_adopted(&self) -> Option<&app::CandidateTakeId> {
        self.last_adopted.as_ref()
    }

    pub fn last_error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn set_phase(&mut self, phase: CandidateStripPhase, cx: &mut Context<Self>) {
        if self.phase != phase {
            self.phase = phase;
            cx.notify();
        }
    }

    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.candidates.is_empty() {
            return;
        }
        let index = index.min(self.candidates.len() - 1);
        if self.selected != index {
            self.selected = index;
            cx.notify();
        }
    }

    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_add(1), cx);
    }

    pub fn select_previous(&mut self, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }

    pub fn ingest(&mut self, mut candidates: Vec<app::CandidateTake>, cx: &mut Context<Self>) {
        if !self.departing.is_empty() {
            let arriving: HashSet<app::CandidateTakeId> =
                candidates.iter().map(|take| take.id().clone()).collect();
            self.departing.retain(|id| !arriving.contains(id));
            let preserved: Vec<app::CandidateTake> = self
                .candidates
                .iter()
                .filter(|take| {
                    self.departing.contains(take.id()) && !arriving.contains(take.id())
                })
                .cloned()
                .collect();
            candidates.extend(preserved);
        }
        self.candidates = candidates;
        if self.selected >= self.candidates.len() {
            self.selected = self.candidates.len().saturating_sub(1);
        }
        if !self.candidates.is_empty() && self.phase == CandidateStripPhase::Idle {
            self.phase = CandidateStripPhase::AwaitingChoice;
        }
        cx.notify();
    }

    fn sync_from_state(&mut self, cx: &mut Context<Self>) {
        let (candidates, generating) = {
            let state = self.app_state.read(cx);
            (
                state
                    .semantic_candidates(&self.node_key)
                    .map(<[app::CandidateTake]>::to_vec),
                state.node_is_generating(&self.node),
            )
        };
        let mut changed = false;
        if let Some(candidates) = candidates {
            if self.candidates != candidates {
                self.refresh_generation = self.refresh_generation.wrapping_add(1);
                self.loading = false;
                self.ingest(candidates, cx);
                changed = true;
            } else {
                cx.notify();
            }
        }
        if generating
            || changed
            || !matches!(
                self.phase,
                CandidateStripPhase::AwaitingVerification | CandidateStripPhase::Failed { .. }
            )
        {
            let phase = candidate_strip_phase(generating, !self.candidates.is_empty());
            if self.phase != phase {
                self.phase = phase;
                cx.notify();
            }
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        let generation = self.refresh_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node_key.clone();
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = crate::state::runtime::run_task(handle.semantic_candidate_takes(node));
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(error) = this.update(cx, |strip, cx| {
                if strip.refresh_generation != generation {
                    return;
                }
                strip.loading = false;
                match result {
                    Ok(candidates) => strip.ingest(candidates, cx),
                    Err(error) => {
                        strip.error = Some(candidate_error_text(&error));
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate strip update failed");
            }
        })
        .detach();
    }

    pub fn adopt_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(take) = self.selected_candidate().cloned() else {
            return;
        };
        self.adopt_take_confirmed(take, window, cx);
    }

    pub fn adopt_take(
        &mut self,
        take: app::CandidateTake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adopt_take_confirmed(take, window, cx);
    }

    fn adopt_take_confirmed(
        &mut self,
        take: app::CandidateTake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adopting || self.discarding || take.is_adopted() || self.departing.contains(take.id()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let request_epoch = epoch.clone();
        let request =
            app::AdoptSemanticTake::new(epoch, self.node_key.clone(), take.id().clone());
        self.adopting = true;
        self.error = None;
        cx.notify();
        let strip = cx.entity();
        let outcome = take.id().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .adopt_semantic_take(request.clone(), Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |strip_state, window, cx| {
                strip_state.adopting = false;
                match result {
                    Ok(receipt) => {
                        strip_state.last_adopted = Some(outcome.clone());
                        strip_state.push_adopted_toast(
                            &strip,
                            request_epoch.clone(),
                            receipt,
                            window,
                            cx,
                        );
                        strip_state.refresh(cx);
                    }
                    Err(error) => {
                        strip_state.error = Some(candidate_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate adoption update failed");
            }
        })
        .detach();
    }

    fn push_adopted_toast(
        &self,
        strip: &Entity<Self>,
        epoch: app::ProjectEpoch,
        receipt: app::TransactionReceipt,
        window: &mut Window,
        cx: &mut App,
    ) {
        let toast_id = SharedString::from(format!("candidate-adopted-{}", self.node.as_str()));
        if !receipt.recorded_in_history() {
            Toast::success(t!("node.candidate.adopted_not_undoable").into_owned())
                .id1::<Self>(toast_id)
                .push(window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let strip = strip.clone();
        let transaction = receipt.transaction().clone();
        Toast::success(t!("node.candidate.adopted").into_owned())
            .id1::<Self>(toast_id)
            .action(
                t!("node.candidate.undo").into_owned(),
                move |_window, cx| {
                    let handle = handle.clone();
                    let strip = strip.clone();
                    let epoch = epoch.clone();
                    let transaction = transaction.clone();
                    let already_adopting = strip.update(cx, |strip_state, cx| {
                        if strip_state.adopting {
                            return true;
                        }
                        strip_state.adopting = true;
                        cx.notify();
                        false
                    });
                    if already_adopting {
                        return;
                    }
                    cx.spawn(async move |cx| {
                        let result = handle.undo_project_transaction(epoch, transaction).await;
                        strip.update(cx, |strip_state, cx| {
                            strip_state.adopting = false;
                            match result {
                                Ok(_) => strip_state.refresh(cx),
                                Err(error) => {
                                    strip_state.error = Some(candidate_error_text(&error));
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                },
            )
            .push(window, cx);
    }

    pub fn set_source_entity_hint(
        &mut self,
        hint: Option<(app::SymbolId, app::SymbolId)>,
        cx: &mut Context<Self>,
    ) {
        self.source_entity_hint = hint;
        cx.notify();
    }

    pub fn set_open_trash_handler(
        &mut self,
        handler: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.open_trash = Some(Rc::new(handler));
        cx.notify();
    }

    pub(crate) fn set_scratch_entity_target(
        &mut self,
        target: Option<ScratchEntityTarget>,
        cx: &mut Context<Self>,
    ) {
        self.scratch_entity_target = target;
        cx.notify();
    }

    pub fn recommended_entity_target(&self, cx: &App) -> Option<RecommendedEntityTarget> {
        let snapshot = self.app_state.read(cx).handle().semantic_snapshot().ok()?;
        resolve_recommended_entity_target(
            snapshot.core(),
            &self.node_key,
            self.source_entity_hint.as_ref(),
        )
    }

    fn execute_candidate_action(
        &mut self,
        action: PendingCandidateAction,
        take: app::CandidateTake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adopting || self.discarding || self.departing.contains(take.id()) {
            return;
        }
        match action {
            PendingCandidateAction::SaveToEntity(target_spec) => {
                self.run_entity_save_action(false, target_spec, take, window, cx);
            }
            PendingCandidateAction::AdoptAndSave(target_spec) => {
                self.run_entity_save_action(true, target_spec, take, window, cx);
            }
        }
    }

    fn scratch_save_clicked(
        &mut self,
        index: usize,
        new_variant: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.scratch_entity_target.clone() else {
            return;
        };
        let Some(take) = self.candidates.get(index).cloned() else {
            return;
        };
        if take.is_adopted() {
            return;
        }
        let spec = if new_variant {
            let Some(new_variant) = target.new_variant else {
                return;
            };
            CandidateEntityTarget {
                entity: target.entity,
                variant: new_variant.variant,
                display_label: new_variant.display_label,
                placement: app::EntityMediaPlacement::Append,
                new_variant_name: Some(new_variant.name),
            }
        } else {
            CandidateEntityTarget {
                entity: target.entity,
                variant: target.variant,
                display_label: target.display_label,
                placement: app::EntityMediaPlacement::Append,
                new_variant_name: None,
            }
        };
        self.selected = index;
        self.execute_candidate_action(
            PendingCandidateAction::AdoptAndSave(spec),
            take,
            window,
            cx,
        );
    }

    fn run_entity_save_action(
        &mut self,
        adopt_and_save: bool,
        target_spec: CandidateEntityTarget,
        take: app::CandidateTake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let Some(entity_row) = snapshot.resolve_row(target_spec.entity.as_str()) else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let entity_file = entity_row.file().to_owned();
        let request_epoch = epoch.clone();
        let node = self.node_key.clone();
        let outcome = take.id().clone();
        self.adopting = true;
        self.error = None;
        cx.notify();
        let strip = cx.entity();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let entity_path = app::WorkspacePath::parse(&entity_file)?;
                let entity_bytes = handle.read_project_file(&entity_path).await?;
                let entity_revision = app::FileRevision::from_bytes(&entity_bytes);
                let mut target = app::EntityMediaTarget::new(
                    target_spec.entity.clone(),
                    target_spec.variant.clone(),
                    entity_revision,
                    target_spec.placement,
                );
                if let Some(name) = target_spec.new_variant_name.clone() {
                    target = target.with_new_variant_name(name);
                }
                if adopt_and_save {
                    let adopt =
                        app::AdoptSemanticTake::new(epoch, node, take.id().clone());
                    handle
                        .adopt_semantic_take_and_save(adopt, target, Default::default())
                        .await
                        .map(|receipt| receipt.transaction().clone())
                } else {
                    let source = app::EntityImageSource::candidate(node, take.id().clone());
                    let save = app::SaveEntityImageRequest::new(epoch, source, target);
                    handle
                        .save_entity_image(save, Default::default())
                        .await
                        .map(|receipt| receipt.transaction().clone())
                }
            }
            .await;
            if let Err(error) = this.update_in(cx, |strip_state, window, cx| {
                strip_state.adopting = false;
                match result {
                    Ok(receipt) => {
                        if adopt_and_save {
                            strip_state.last_adopted = Some(outcome.clone());
                            strip_state.push_adopted_toast(
                                &strip,
                                request_epoch.clone(),
                                receipt,
                                window,
                                cx,
                            );
                        } else {
                            Toast::success(t!("node.candidate.saved_to_entity").into_owned())
                                .push(window, cx);
                        }
                        strip_state.refresh(cx);
                    }
                    Err(error) => {
                        strip_state.error = Some(candidate_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate entity save update failed");
            }
        })
        .detach();
    }

    fn adopt_clicked(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(take) = self.candidates.get(index).cloned() {
            self.selected = index;
            self.adopt_take_confirmed(take, window, cx);
        }
    }

    fn adopt_and_save_clicked(
        &mut self,
        index: usize,
        target: RecommendedEntityTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(take) = self.candidates.get(index).cloned()
            && !take.is_adopted()
        {
            self.selected = index;
            self.execute_candidate_action(
                PendingCandidateAction::AdoptAndSave(target.into()),
                take,
                window,
                cx,
            );
        }
    }

    fn save_only_clicked(
        &mut self,
        take_id: &app::CandidateTakeId,
        target: RecommendedEntityTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((index, take)) = self
            .candidates
            .iter()
            .enumerate()
            .find(|(_, candidate)| candidate.id() == take_id)
            .map(|(index, candidate)| (index, candidate.clone()))
        {
            self.selected = index;
            self.execute_candidate_action(
                PendingCandidateAction::SaveToEntity(target.into()),
                take,
                window,
                cx,
            );
        }
    }

    fn preview_origin(
        &self,
        item_id: ElementId,
        presentation: Option<ThumbnailPresentation>,
    ) -> ViewerOrigin {
        let origin = ViewerOrigin::new(item_id, Bounds::default(), self.focus_handle.clone());
        match presentation {
            Some(presentation) => origin.thumbnail(presentation),
            None => origin,
        }
    }

    fn thumbnail_presentation(
        &self,
        item: &MediaItem,
        window: &Window,
        cx: &App,
    ) -> Option<ThumbnailPresentation> {
        let theme = cx.global::<AppTheme>();
        let compact = compact_candidate_layout(
            window.viewport_size().height,
            self.measured_width.get(),
            theme,
        );
        let frame_size = candidate_thumbnail_size(theme, compact);
        let request = ThumbnailRequest::new(
            item.clone(),
            frame_size,
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        let presentation = semantic_thumbnail_presentation(
            &request,
            &self.thumbnail_cache,
            &self.extraction,
            cx,
        );
        presentation.image().is_some().then_some(presentation)
    }

    fn handle_viewer_result(&mut self, result: ViewerOpenResult, cx: &mut Context<Self>) {
        match result {
            ViewerOpenResult::HostUnavailable => {
                self.error = Some(t!("node.candidate.viewer_unavailable").into_owned().into());
                cx.notify();
            }
            ViewerOpenResult::Opened
            | ViewerOpenResult::Empty
            | ViewerOpenResult::OverlayActive => {}
        }
    }

    fn preview_clicked(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select(index, cx);
        self.open_preview(index, window, cx);
    }

    fn open_preview(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(take) = self.candidates.get(index).cloned() else {
            return;
        };
        let Some(media) = candidate_media_source(take.preview(), take.media_path()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let now = now_milliseconds();
        let result = if media.asset_type == app::AssetType::Image {
            let images = preview_images(&self.candidates, &self.node, now);
            let Some(target) = preview_target(images, index) else {
                return;
            };
            let PreviewTarget {
                items,
                index: preview_index,
                item_id,
            } = target;
            let presentation = items
                .get(preview_index)
                .and_then(|item| self.thumbnail_presentation(item, window, cx));
            let origin = Some(self.preview_origin(item_id, presentation));
            MediaViewer::open(handle, items, preview_index, origin, window, cx)
        } else if media.is_previewable() {
            let Some(item) = preview_media_item(&self.node, &take, now) else {
                return;
            };
            let item_id = item.id().clone();
            let presentation = (media.asset_type == app::AssetType::Video)
                .then(|| self.thumbnail_presentation(&item, window, cx))
                .flatten();
            let origin = Some(self.preview_origin(item_id, presentation));
            MediaViewer::open(handle, vec![item], 0, origin, window, cx)
        } else {
            return;
        };
        self.handle_viewer_result(result, cx);
    }

    fn compare_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = now_milliseconds();
        let images = preview_images(&self.candidates, &self.node, now);
        let Some((before_index, after_index)) = compare_pair_indices(&images, self.selected) else {
            return;
        };
        let (Some(before), Some(after)) = (images.get(before_index), images.get(after_index))
        else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let result = MediaViewer::open_compare(
            handle,
            before.item.clone(),
            after.item.clone(),
            None,
            window,
            cx,
        );
        self.handle_viewer_result(result, cx);
    }

    fn mark_departing(&mut self, ids: Vec<app::CandidateTakeId>, cx: &mut Context<Self>) {
        let mut incoming = Vec::new();
        for id in ids {
            if !self.departing.contains(&id) && !incoming.contains(&id) {
                incoming.push(id);
            }
        }
        if incoming.is_empty() {
            return;
        }
        self.departing.extend(incoming.iter().cloned());
        if let Some(remaining) = self
            .candidates
            .iter()
            .position(|take| !self.departing.contains(take.id()))
        {
            self.selected = remaining;
        } else {
            self.selected = 0;
        }
        let delay = cx.global::<AppTheme>().style.motion.fast;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |strip, cx| {
                    for id in &incoming {
                        if let Some(position) = strip
                            .departing
                            .iter()
                            .position(|departing| departing == id)
                        {
                            strip.departing.remove(position);
                        }
                    }
                    strip
                        .candidates
                        .retain(|take| !incoming.contains(take.id()));
                    if strip.selected >= strip.candidates.len() {
                        strip.selected = strip.candidates.len().saturating_sub(1);
                    }
                    if strip.candidates.is_empty()
                        && strip.phase == CandidateStripPhase::AwaitingChoice
                    {
                        strip.phase = CandidateStripPhase::Idle;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn discard_take(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(take) = self.candidates.get(index).cloned() else {
            return;
        };
        if take.is_adopted() || self.departing.contains(take.id()) {
            return;
        }
        self.discard_takes(vec![take.id().clone()], window, cx);
    }

    fn discard_other_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<app::CandidateTakeId> = self
            .candidates
            .iter()
            .filter(|take| !take.is_adopted() && !self.departing.contains(take.id()))
            .map(|take| take.id().clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.discard_takes(ids, window, cx);
    }

    fn discard_takes(
        &mut self,
        ids: Vec<app::CandidateTakeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.discarding || self.adopting || ids.is_empty() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            let message = t!("node.candidate.project_unavailable").into_owned();
            Toast::error(message).push(window, cx);
            return;
        };
        let node_key = self.node_key.clone();
        let strip = cx.entity();
        let open_trash = self.open_trash.clone();
        self.discarding = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let request = app::DiscardSemanticTakes::new(epoch, node_key, ids);
            let result = handle
                .discard_semantic_takes(request, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |strip_state, window, cx| {
                strip_state.discarding = false;
                match result {
                    Ok(report) => {
                        let discarded = report.discarded().to_vec();
                        let trash_ids = report.trash().to_vec();
                        strip_state.mark_departing(discarded.clone(), cx);
                        let count = discarded.len();
                        let message = if count == 1 {
                            t!("node.candidate.discarded_toast_one").into_owned()
                        } else {
                            localize_count("node.candidate.discarded_toast", count)
                        };
                        let toast_id = SharedString::from(format!(
                            "candidate-discarded-{}",
                            strip_state.node.as_str()
                        ));
                        let strip_weak = strip.downgrade();
                        let undo_handle = handle.clone();
                        let undo_ids = trash_ids.clone();
                        let undo_label = t!("node.candidate.undo").into_owned();
                        let view_label = t!("node.candidate.view_trash").into_owned();
                        let view_handler = open_trash.clone();
                        let toast = Toast::success(message)
                            .id1::<Self>(toast_id)
                            .action(undo_label, move |window, cx| {
                                if undo_ids.is_empty() {
                                    return;
                                }
                                let handle = undo_handle.clone();
                                let ids = undo_ids.clone();
                                let strip_weak = strip_weak.clone();
                                let window_handle = window.window_handle();
                                cx.spawn(async move |cx| {
                                    let result = handle.restore_trash_entries(ids).await;
                                    let (refresh, failure) = match result {
                                        Ok(report) => {
                                            let failure = report.outcomes().iter().find_map(
                                                |outcome| match outcome {
                                                    app::TrashRestoreOutcome::Failed {
                                                        error,
                                                        ..
                                                    } => Some(
                                                        crate::i18n::localize_error(error).message,
                                                    ),
                                                    _ => None,
                                                },
                                            );
                                            (true, failure)
                                        }
                                        Err(error) => (
                                            false,
                                            Some(crate::i18n::localize_error(&error).message),
                                        ),
                                    };
                                    cx.update(|cx| {
                                        if refresh
                                            && let Some(strip) = strip_weak.upgrade()
                                        {
                                            strip.update(cx, |strip, cx| strip.refresh(cx));
                                        }
                                        if let Some(message) = failure
                                            && let Err(error) = window_handle.update(
                                                cx,
                                                move |_, window, cx| {
                                                    Toast::error(message).push(window, cx);
                                                },
                                            )
                                        {
                                            logging::warn!(
                                                reason = ?error,
                                                "candidate undo toast failed"
                                            );
                                        }
                                    });
                                })
                                .detach();
                            })
                            .action(view_label, move |window, cx| {
                                if let Some(handler) = &view_handler {
                                    handler(window, cx);
                                }
                            });
                        toast.push(window, cx);
                        strip_state.refresh(cx);
                    }
                    Err(error) => {
                        let message = crate::i18n::localize_error(&error).message;
                        Toast::error(message).push(window, cx);
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate discard update failed");
            }
        })
        .detach();
    }

    fn candidate_action_bar(
        &self,
        index: usize,
        take: &app::CandidateTake,
        recommended: Option<RecommendedEntityTarget>,
        saves_to_entity: bool,
        preview_enabled: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let targets_state = self.app_state.clone();
        let strip_weak = cx.weak_entity();
        let node_str = self.node.as_str().to_owned();
        let take_id = take.id().to_string();
        let adopted = take.is_adopted();
        let scratch_target = self.scratch_entity_target.clone();
        h_flex()
            .min_w_0()
            .items_center()
            .flex_wrap()
            .gap(theme.style.space.control_gap)
            .when(scratch_target.is_none(), |row| {
                row.when_some(recommended.clone(), |row, target| {
                    let label = t!(
                        "node.candidate.adopt_and_save",
                        target = target.display_label
                    );
                    row.child(
                        action_button_sized(
                            SharedString::from(format!(
                                "candidate-adopt-save-{}-{}",
                                self.node.as_str(),
                                take.id()
                            )),
                            !self.adopting && !adopted,
                            ComponentSize::Small,
                            cx,
                        )
                        .label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.adopt_and_save_clicked(index, target.clone(), window, cx);
                        })),
                    )
                })
                .child(
                    action_button_sized(
                        SharedString::from(format!(
                            "candidate-adopt-{}-{}",
                            self.node.as_str(),
                            take.id()
                        )),
                        !self.adopting && !adopted,
                        ComponentSize::Small,
                        cx,
                    )
                    .label(if recommended.is_some() {
                        t!("node.candidate.adopt_only")
                    } else {
                        t!("node.candidate.adopt")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.adopt_clicked(index, window, cx);
                    })),
                )
                .when(saves_to_entity, |row| {
                    let target_take_id = take.id().clone();
                    row.child(
                        SelectTrigger::new(SharedString::from(format!(
                            "candidate-save-entity-{node_str}-{take_id}"
                        )))
                        .with_size(ComponentSize::Small)
                        .disabled(self.adopting)
                        .label(t!("node.candidate.save_to_entity"))
                        .dropdown_menu(move |menu, _, cx| {
                            entity_save_targets(&targets_state, cx)
                                .iter()
                                .fold(menu, |menu, target| {
                                    let save_strip = strip_weak.clone();
                                    let save_target = target.clone();
                                    let save_take_id = target_take_id.clone();
                                    let primary_strip = strip_weak.clone();
                                    let mut primary_target = target.clone();
                                    let primary_take_id = target_take_id.clone();
                                    primary_target.placement =
                                        app::EntityMediaPlacement::SetPrimary;
                                    let append_label = format!(
                                        "{} ({})",
                                        target.display_label,
                                        t!("node.candidate.placement.append")
                                    );
                                    let primary_label = format!(
                                        "{} ({})",
                                        target.display_label,
                                        t!("node.candidate.placement.set_primary")
                                    );
                                    menu.item(
                                        check_menu_item(append_label, false, None, cx).on_click(
                                            move |_, window, cx| {
                                                if let Some(strip) = save_strip.upgrade() {
                                                    strip.update(cx, |this, cx| {
                                                        this.save_only_clicked(
                                                            &save_take_id,
                                                            save_target.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            },
                                        ),
                                    )
                                    .item(
                                        check_menu_item(primary_label, false, None, cx).on_click(
                                            move |_, window, cx| {
                                                if let Some(strip) = primary_strip.upgrade() {
                                                    strip.update(cx, |this, cx| {
                                                        this.save_only_clicked(
                                                            &primary_take_id,
                                                            primary_target.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            },
                                        ),
                                    )
                                })
                        }),
                    )
                })
            })
            .when_some(scratch_target, |row, target| {
                row.child(
                    action_button_sized(
                        SharedString::from(format!(
                            "candidate-save-entity-{}-{}",
                            self.node.as_str(),
                            take.id()
                        )),
                        !self.adopting && !adopted,
                        ComponentSize::Small,
                        cx,
                    )
                    .label(t!("workspace.inspector.scratch_generation.save_to_entity"))
                    .accessibility_label(t!(
                        "workspace.inspector.scratch_generation.save_to_entity_target",
                        target = target.display_label
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.scratch_save_clicked(index, false, window, cx);
                    })),
                )
                .when_some(target.new_variant, |row, new_variant| {
                    row.child(
                        action_button_sized(
                            SharedString::from(format!(
                                "candidate-save-new-variant-{}-{}",
                                self.node.as_str(),
                                take.id()
                            )),
                            !self.adopting && !adopted,
                            ComponentSize::Small,
                            cx,
                        )
                        .label(t!(
                            "workspace.inspector.scratch_generation.save_as_new_variant"
                        ))
                        .accessibility_label(t!(
                            "workspace.inspector.scratch_generation.save_as_new_variant_target",
                            target = new_variant.display_label
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.scratch_save_clicked(index, true, window, cx);
                        })),
                    )
                })
            })
            .when_some(preview_enabled, |row, enabled| {
                let label = if enabled {
                    t!("node.candidate.preview_media").into_owned()
                } else {
                    t!("media.frame.missing").into_owned()
                };
                row.child(
                    IconButton::new(
                        ElementId::Name(
                            format!("candidate-preview-button-{node_str}-{take_id}").into(),
                        ),
                        concept(Concept::Preview),
                        label,
                    )
                    .variant(IconButtonVariant::Outline)
                    .with_size(ComponentSize::Small)
                    .disabled(!enabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.preview_clicked(index, window, cx);
                    })),
                )
            })
            .child({
                let departing = self.departing.contains(take.id());
                let busy = self.discarding || self.adopting || departing;
                let reason = if adopted {
                    t!("node.candidate.discard_adopted_reason").into_owned()
                } else if busy {
                    t!("node.candidate.discard_in_progress").into_owned()
                } else {
                    t!("node.candidate.discard_action").into_owned()
                };
                let label = if adopted {
                    reason.clone()
                } else {
                    t!("node.candidate.discard_action").into_owned()
                };
                let tooltip = if adopted {
                    reason
                } else if busy {
                    t!("node.candidate.discard_in_progress").into_owned()
                } else {
                    label.clone()
                };
                IconButton::new(
                    ElementId::Name(
                        format!(
                            "candidate-discard-{}-{}",
                            self.node.as_str(),
                            take.id()
                        )
                        .into(),
                    ),
                    concept(Concept::Delete),
                    label,
                )
                .variant(IconButtonVariant::Outline)
                .with_size(ComponentSize::Small)
                .disabled(busy || adopted)
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.focus_handle.focus(window, cx);
                    this.discard_take(index, window, cx);
                }))
            })
            .into_any_element()
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" | "left" => self.select_previous(cx),
            "down" | "right" => self.select_next(cx),
            "enter" => self.adopt_selected(window, cx),
            "space" => {
                cx.stop_propagation();
                self.open_preview(self.selected, window, cx);
            }
            "delete" | "backspace" => {
                if self.selected_candidate().is_some_and(|take| !take.is_adopted()) {
                    cx.stop_propagation();
                    self.discard_take(self.selected, window, cx);
                }
            }
            _ => {}
        }
    }
}

impl Render for CandidateStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let now = now_milliseconds();
        let selected_index = self.selected;
        let scale = window.scale_factor();
        let viewport_height = window.viewport_size().height;
        let compact = compact_candidate_layout(
            viewport_height,
            self.measured_width.get(),
            &theme,
        );
        let card_width = candidate_card_width(&theme, compact);
        let card_padding = candidate_card_padding(&theme, compact);
        let thumbnail_size = candidate_thumbnail_size(&theme, compact);
        let image_previews = preview_images(&self.candidates, &self.node, now);
        let video_previews = preview_videos(&self.candidates, &self.node, now);
        let video_items = video_previews
            .iter()
            .map(|preview| preview.item.clone())
            .collect::<Vec<_>>();
        let thumbnail_requests = image_previews
            .iter()
            .map(|image| {
                (
                    image.candidate_index,
                    ThumbnailRequest::new(
                        image.item.clone(),
                        thumbnail_size,
                        scale,
                        MediaFit::Contain,
                        DecodeTier::Thumbnail,
                    ),
                )
            })
            .collect::<Vec<_>>();
        let interest_requests = thumbnail_requests
            .iter()
            .map(|(_, request)| request.clone())
            .collect::<Vec<_>>();
        let interest_cache = self.thumbnail_cache.clone();
        let render_extraction = self.extraction.clone();
        let extraction_owner = self.extraction_owner.clone();
        let recommended = self.recommended_entity_target(cx);
        let saves_to_entity = self
            .app_state
            .read(cx)
            .handle()
            .semantic_snapshot()
            .ok()
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(self.node_key.scope(), self.node.as_str())
                    .and_then(|row| row.generation_kind())
            })
            == Some(app::GenerationKind::Image);
        let compare_available = image_previews.len() >= 2;
        let has_adopted = self.candidates.iter().any(|take| take.is_adopted());
        let discard_others_available = has_adopted
            && self
                .candidates
                .iter()
                .any(|take| !take.is_adopted() && !self.departing.contains(take.id()));
        let discard_others_disabled = self.discarding || self.adopting;
        let rows = self
            .candidates
            .iter()
            .enumerate()
            .map(|(index, take)| {
                let cost = candidate_cost(take);
                let adopted = take.is_adopted();
                let departing = self.departing.contains(take.id());
                let exit_opacity = motion::transition(
                    ElementId::Name(
                        format!(
                            "candidate-exit-{}-{}",
                            self.node.as_str(),
                            take.id()
                        )
                        .into(),
                    ),
                    if departing { 0.0 } else { 1.0 },
                    MotionDuration::Fast,
                    MotionEasing::Exit,
                    MotionChannel::Opacity,
                    window,
                    cx,
                );
                let departure_id = take.id().clone();
                let days = candidate_trash_days(take, now);
                let time = candidate_time(take, now);
                let media = candidate_media_source(take.preview(), take.media_path());
                let presentation = thumbnail_requests
                    .iter()
                    .find(|(candidate_index, _)| *candidate_index == index)
                    .map(|(_, request)| self.thumbnail_cache.read(cx).presentation(request));
                let video = video_previews
                    .iter()
                    .find(|preview| preview.candidate_index == index)
                    .map(|preview| {
                        candidate_video_thumbnail(self.extraction.read(cx), &preview.item)
                    });
                let card_body = if let Some(media) = media {
                    let previewable = media.is_previewable();
                    let spec_label = candidate_spec_label(take.preview());
                    let thumbnail_on_click = cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.preview_clicked(index, window, cx);
                    });
                    let has_metadata = cost.is_some() || days.is_some() || adopted;
                    let thumbnail = candidate_thumbnail(
                        &self.node,
                        take.id(),
                        take.preview(),
                        take.media_path(),
                        presentation,
                        video,
                        thumbnail_size,
                        &theme,
                        previewable,
                        thumbnail_on_click,
                    );
                    if compact {
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .when_some(thumbnail, |row, thumbnail| {
                                row.child(
                                    div()
                                        .w(thumbnail_size.width)
                                        .flex_shrink_0()
                                        .child(thumbnail),
                                )
                            })
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(theme.style.space.control_gap * 0.5)
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .min_w_0()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(theme.style.space.control_gap * 0.5)
                                            .child(
                                                typography(
                                                    div().min_w_0().truncate(),
                                                    TypographyRole::Body,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .child(spec_label),
                                            )
                                            .child(
                                                typography(
                                                    div().flex_shrink_0(),
                                                    TypographyRole::Caption,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.muted)
                                                .child(time),
                                            )
                                            .when(has_metadata, |row| {
                                                row.child(candidate_metadata(
                                                    cost, days, adopted, &theme, cx,
                                                ))
                                            }),
                                    )
                                    .child(self.candidate_action_bar(
                                        index,
                                        take,
                                        recommended.clone(),
                                        saves_to_entity,
                                        Some(previewable),
                                        cx,
                                    )),
                            )
                    } else {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .when_some(thumbnail, |card, thumbnail| card.child(thumbnail))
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
                                            ComponentSize::Small,
                                            cx,
                                        )
                                        .child(spec_label),
                                    )
                                    .child(
                                        typography(
                                            div().flex_shrink_0(),
                                            TypographyRole::Caption,
                                            ComponentSize::Small,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.muted)
                                        .child(time),
                                    ),
                            )
                            .when(has_metadata, |card| {
                                card.child(candidate_metadata(cost, days, adopted, &theme, cx))
                            })
                            .child(self.candidate_action_bar(
                                index,
                                take,
                                recommended.clone(),
                                saves_to_entity,
                                Some(previewable),
                                cx,
                            ))
                    }
                } else {
                    let preview = preview_label(take.preview());
                    v_flex()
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
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .child(preview),
                                )
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(time),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .justify_between()
                                .gap(theme.style.space.control_gap)
                                .child(candidate_metadata(cost, days, adopted, &theme, cx))
                                .child(self.candidate_action_bar(
                                    index,
                                    take,
                                    recommended.clone(),
                                    saves_to_entity,
                                    None,
                                    cx,
                                )),
                        )
                };
                let selected = index == selected_index;
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(card_padding)
                    .interactive(SharedString::from(format!(
                        "candidate-{}-{}",
                        self.node.as_str(),
                        take.id()
                    )))
                    .selected(selected)
                    .w_full()
                    .min_w_0()
                    .opacity(exit_opacity)
                    .child(card_body)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.departing.contains(&departure_id) {
                            return;
                        }
                        this.select(index, cx);
                        this.focus_handle.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let width_measurement = self.measured_width.clone();
        let measurement_theme = theme.clone();
        let view_id = cx.entity_id();
        v_flex()
            .on_prepaint(move |bounds, window, _| {
                let width = bounds.size.width;
                if width_measurement.get() == Some(width) {
                    return;
                }
                width_measurement.set(Some(width));
                if compact_candidate_layout(viewport_height, Some(width), &measurement_theme)
                    != compact
                {
                    window.on_next_frame(move |_, cx| cx.notify(view_id));
                }
            })
            .on_children_prepainted(move |_, window, cx| {
                let interest_current = interest_cache
                    .read(cx)
                    .matches_interest(&interest_requests, &[]);
                let interest_cache = interest_cache.clone();
                let interest_requests = interest_requests.clone();
                let extraction = render_extraction.clone();
                let extraction_owner = extraction_owner.clone();
                let video_items = video_items.clone();
                window.defer(cx, move |window, cx| {
                    if !interest_current {
                        interest_cache.update(cx, |cache, cx| {
                            cache.replace_interest(interest_requests, Vec::new(), window, cx)
                        });
                    }
                    extraction.update(cx, |extraction, cx| {
                        request_video_posters(extraction, &extraction_owner, &video_items, cx);
                    });
                });
            })
            .id(ElementId::Name(
                format!("candidate-strip-{}", self.node.as_str()).into(),
            ))
            .test_support()
            .track_focus(&self.focus_handle)
            .key_context("CandidateStrip")
            .on_key_down(cx.listener(Self::key_down))
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::SectionTitle, size, cx)
                            .child(t!("node.candidate.title")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .when(compare_available, |row| {
                                row.child(
                                    action_button_sized(
                                        SharedString::from(format!(
                                            "candidate-compare-{}",
                                            self.node.as_str()
                                        )),
                                        true,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .label(t!("node.candidate.compare"))
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.compare_selected(window, cx);
                                        },
                                    )),
                                )
                            })
                            .when(discard_others_available, |row| {
                                row.child(
                                    action_button_sized(
                                        SharedString::from(format!(
                                            "candidate-discard-others-{}",
                                            self.node.as_str()
                                        )),
                                        !discard_others_disabled,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .ghost()
                                    .icon(Icon::new(concept(Concept::Delete)))
                                    .label(t!("node.candidate.discard_others"))
                                    .when(discard_others_disabled, |button| {
                                        button.tooltip(t!("node.candidate.discard_in_progress"))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.focus_handle.focus(window, cx);
                                        this.discard_other_candidates(window, cx);
                                    })),
                                )
                            })
                            .child(StatusBadge::new(
                                self.phase.tone(),
                                t!(self.phase.label_key()),
                            )),
                    ),
            )
            .when(self.phase == CandidateStripPhase::Running, |strip| {
                strip.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(StatusDot::new(StatusTone::Running))
                        .child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(t!("node.candidate.generating")),
                        ),
                )
            })
            .when(self.loading, |strip| {
                strip.child(
                    typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("node.candidate.loading")),
                )
            })
            .when(
                self.candidates.is_empty()
                    && !self.loading
                    && !matches!(
                        self.phase,
                        CandidateStripPhase::Idle | CandidateStripPhase::Running
                    ),
                |strip| {
                    strip.child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!(self.phase.label_key())),
                    )
                },
            )
            .when(!self.candidates.is_empty(), |strip| {
                strip.child(
                    HorizontalScroller::new(ElementId::Name(
                        format!("candidate-strip-row-{}", self.node.as_str()).into(),
                    ))
                    .item_width(card_width)
                    .children(rows),
                )
            })
            .when_some(self.error.clone(), |strip, error| {
                strip.child(
                    typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                        .text_color(theme.colors.status.danger)
                        .child(error),
                )
            })
    }
}

fn resolve_recommended_entity_target(
    snapshot: &project_model::SemanticSnapshot,
    node: &app::NodeKey,
    hint: Option<&(app::SymbolId, app::SymbolId)>,
) -> Option<RecommendedEntityTarget> {
    let row = snapshot.row_in_scope(node.scope(), node.id().as_str())?;
    if row.generation_kind() != Some(app::GenerationKind::Image) {
        return None;
    }
    let prompt = row.generation_prompt()?;
    let desc_targets = extract_desc_entity_targets(prompt, snapshot);
    if desc_targets.len() != 1 {
        return None;
    }
    let (entity, variant) = desc_targets.into_iter().next()?;
    if let Some((hint_entity, hint_variant)) = hint
        && (hint_entity != &entity || hint_variant != &variant)
    {
        return None;
    }
    let entity_row = snapshot.resolve_row(entity.as_str())?;
    if entity_row.category() != app::SymbolCategory::Entity
        || entity_row.entity_kind() == Some(app::EntityKind::Voice)
    {
        return None;
    }
    let display_label = if variant.as_str() == "default" {
        entity_row.display_name().to_owned()
    } else {
        let variant_address = format!("{}/{}", entity.as_str(), variant.as_str());
        let variant_name = snapshot
            .resolve_row(&variant_address)
            .map(project_model::SymbolRow::display_name)
            .unwrap_or_else(|| variant.as_str());
        format!("{} · {variant_name}", entity_row.display_name())
    };
    Some(RecommendedEntityTarget {
        entity,
        variant,
        display_label,
        placement: app::EntityMediaPlacement::Append,
    })
}

fn extract_desc_entity_targets(
    prompt: &str,
    snapshot: &project_model::SemanticSnapshot,
) -> Vec<(app::SymbolId, app::SymbolId)> {
    let mut found = Vec::new();
    let mut rest = prompt;
    while let Some(at_pos) = rest.find('@') {
        let after = &rest[at_pos + 1..];
        let (token, advance) = if let Some(braced) = after.strip_prefix('{') {
            if let Some(close) = braced.find('}') {
                (&braced[..close], close + 2)
            } else {
                break;
            }
        } else {
            let token_len = after
                .find(|ch: char| {
                    !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '/' | '#'))
                })
                .unwrap_or(after.len());
            (&after[..token_len], token_len)
        };
        if let Some(base) = token.strip_suffix("#desc") {
            let mut parts = base.split('/');
            if let Some(root_str) = parts.next()
                && let Ok(entity_id) = app::SymbolId::parse(root_str)
                && let Some(entity_row) = snapshot.resolve_row(entity_id.as_str())
                && entity_row.category() == app::SymbolCategory::Entity
                && entity_row.entity_kind() != Some(app::EntityKind::Voice)
            {
                let variant_str = parts.next().unwrap_or("default");
                if let Ok(variant_id) = app::SymbolId::parse(variant_str) {
                    let pair = (entity_id, variant_id);
                    if !found.contains(&pair) {
                        found.push(pair);
                    }
                }
            }
        }
        rest = &after[advance..];
    }
    found
}

pub(crate) fn entity_save_targets(
    app_state: &Entity<AppState>,
    cx: &App,
) -> Vec<RecommendedEntityTarget> {
    let Ok(snapshot) = app_state.read(cx).handle().semantic_snapshot() else {
        return Vec::new();
    };
    let core = snapshot.core();
    let mut targets = core
        .symbols()
        .filter(|variant| variant.category() == app::SymbolCategory::Variant)
        .filter_map(|variant| {
            let entity = core.row(variant.root().as_str())?;
            if entity.entity_kind() == Some(app::EntityKind::Voice) {
                return None;
            }
            let variant_id = variant.members().first()?.clone();
            let display_label = if variant_id.as_str() == "default" {
                entity.display_name().to_owned()
            } else {
                format!("{} · {}", entity.display_name(), variant.display_name())
            };
            Some(RecommendedEntityTarget {
                entity: variant.root().clone(),
                variant: variant_id,
                display_label,
                placement: app::EntityMediaPlacement::Append,
            })
        })
        .collect::<Vec<_>>();
    targets.sort_by(|left, right| left.display_label.cmp(&right.display_label));
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::time::Instant;

    use app::test_support::{ScriptedTextProvider, ScriptedTextStep, TestAppHarness, TextEvent};
    use app::{
        CandidateTakeId, CandidateTakePreview, CreativeDefaults, FinishReason, MediaType,
        ModelConfig, NewSemanticProject, ProjectId, Protocol, ProviderConfig, SymbolId,
        TaskId, TextProviderChange, TrashQuery, WorkspacePath,
    };
    use gpui_kit::component::Root;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, ElementId, IntoElement, Render, Role, TestAppContext,
        VisualTestContext, Window, div, px,
    };
    use rust_i18n::t;
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use crate::design::toast::ToastLayer;
    use crate::state::AppState;

    const TEXT_NODE_XML: &str = r#"<text-gen id="line" name="Line">
  <params provider="local-test" model="test-model" />
  <prompt>write a line</prompt>
</text-gen>
"#;

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn wait_until(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        mut ready: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            window.run_until_parked();
            if ready(window) {
                return;
            }
            assert!(Instant::now() < deadline, "candidate UI condition was not reached");
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn toast_child(sequence: u64, name: &'static str) -> ElementId {
        ElementId::NamedChild(
            Arc::new(ElementId::NamedInteger("toast".into(), sequence)),
            name.into(),
        )
    }

    fn start_generation_runtime() -> tokio::runtime::Runtime {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        runtime
    }

    fn open_candidate_strip_window(
        cx: &mut TestAppContext,
        state: Entity<AppState>,
        node_key: app::NodeKey,
    ) -> (Entity<CandidateStrip>, &mut VisualTestContext) {
        let slot = Rc::new(RefCell::new(None));
        let slot_inner = slot.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let strip =
                cx.new(|cx| CandidateStrip::new(state.clone(), node_key.clone(), cx));
            *slot_inner.borrow_mut() = Some(strip.clone());
            Root::new(strip, window, cx)
        });
        let strip = slot.borrow().clone().expect("candidate strip");
        (strip, window)
    }

    #[gpui_kit::test]
    fn discarding_a_candidate_offers_undo_and_restores_the_trash_entries(
        cx: &mut TestAppContext,
    ) {
        let runtime = start_generation_runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let provider = Arc::new(ScriptedTextProvider::new());
        provider.push_step(ScriptedTextStep::events(vec![
            TextEvent::TextDelta {
                block_id: "block-1".to_owned(),
                text: "the written line".to_owned(),
            },
            TextEvent::Finished {
                reason: FinishReason::Stop,
            },
        ]));
        harness.install_text_provider(provider);
        let settings = runtime.block_on(handle.settings()).expect("settings");
        let config = ProviderConfig::new(
            "local-test",
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_label("Local Test")
        .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
        runtime
            .block_on(handle.apply_text_provider_settings(
                settings.revision().clone(),
                TextProviderChange::Upsert {
                    config,
                    api_key: Some("test-key".to_owned()),
                },
            ))
            .expect("text provider settings");
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(
                NewSemanticProject::new(directory.path().to_path_buf(), "Trash")
                    .with_creative_defaults(CreativeDefaults::default()),
            ))
            .expect("project created");
        let node_path =
            WorkspacePath::parse("canvases/main/nodes/line.xml").expect("node path");
        runtime
            .block_on(handle.write_project_file(&node_path, TEXT_NODE_XML, None))
            .expect("node written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let node = app::NodeKey::new(
            app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
            SymbolId::parse("line").expect("node"),
        );
        let takes = runtime
            .block_on(handle.semantic_generation_execute_text_for_test(
                node.clone(),
                TaskId::new(),
                "write a line".to_owned(),
                "local-test".to_owned(),
                "test-model".to_owned(),
            ))
            .expect("candidate takes");
        assert_eq!(takes.len(), 1);
        let take_id = takes[0].id().clone();
        install_test_theme(cx);
        cx.update(|cx| ToastLayer::register(cx));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (strip, window) = open_candidate_strip_window(cx, state, node);
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| strip.read(cx).candidates().len() == 1)
        });
        let discard_id = format!("candidate-discard-line-{take_id}");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_ne!(window.find(discard_id.clone()).disabled(), Some(true));
            window.click(discard_id.clone(), cx);
        });
        wait_until(&runtime, window, |window| {
            window.update(|window, cx| {
                window.render_frame(cx);
                window.try_find(toast_child(0, "toast-card")).is_some()
            })
        });
        window.cx.background_executor.advance_clock(Duration::from_millis(450));
        window.run_until_parked();
        let view_label = t!("node.candidate.view_trash").into_owned();
        window.update(|window, cx| {
            window.render_frame(cx);
            let view_action = toast_child(0, "toast-action-1");
            assert_eq!(window.find(view_action).label(), Some(view_label.as_str()));
            window.click(toast_child(0, "toast-action"), cx);
        });
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| {
                let strip = strip.read(cx);
                strip.candidates().iter().any(|take| take.id() == &take_id)
                    && !strip.departing.contains(&take_id)
            })
        });
        let page = runtime.block_on(async {
            handle
                .project_trash(TrashQuery::new())
                .expect("trash task")
                .result()
                .await
                .expect("trash page")
        });
        assert!(
            page.entries().is_empty(),
            "undo restores the trash entries from the discard report"
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn adopted_candidate_discard_button_is_disabled_with_a_reason(cx: &mut TestAppContext) {
        let runtime = start_generation_runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        install_test_theme(cx);
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let node = app::NodeKey::new(
            app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
            SymbolId::parse("shot").expect("node"),
        );
        let (strip, window) = open_candidate_strip_window(cx, state, node.clone());
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| !strip.read(cx).is_loading())
        });
        let take = app::CandidateTake::new(
            CandidateTakeId::new(TaskId::new(), 0),
            ProjectId::new(),
            node,
            CandidateTakePreview::media(MediaType::Image, "image/png", 2048),
            0,
        )
        .with_adopted(true);
        let discard_id = format!("candidate-discard-shot-{}", take.id());
        window.update(|_, cx| {
            strip.update(cx, |strip, cx| strip.ingest(vec![take], cx));
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let button = window.find(discard_id);
            assert_eq!(button.disabled(), Some(true));
            let reason = t!("node.candidate.discard_adopted_reason").into_owned();
            assert_eq!(button.label(), Some(reason.as_str()));
            assert!(window.try_find("candidate-discard-others-shot").is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    struct ThumbnailHost {
        node: SymbolId,
        take_id: CandidateTakeId,
        preview: CandidateTakePreview,
        media_path: Option<String>,
        extraction: Option<(Entity<ExtractionService>, MediaItem)>,
    }

    impl Render for ThumbnailHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.global::<AppTheme>().clone();
            let card_width = theme.style.layout.candidate_card_width;
            let frame_size = GeometrySize {
                width: (card_width
                    - theme.style.space.panel_padding * 2.
                    - theme.style.border.width * 2.)
                    .max(Pixels::ZERO),
                height: theme.style.layout.candidate_thumbnail_height,
            };
            let video = self
                .extraction
                .as_ref()
                .map(|(extraction, item)| candidate_video_thumbnail(extraction.read(cx), item));
            div().size(px(320.)).when_some(
                candidate_thumbnail(
                    &self.node,
                    &self.take_id,
                    &self.preview,
                    self.media_path.as_deref(),
                    None,
                    video,
                    frame_size,
                    &theme,
                    true,
                    |_, _, _| {},
                ),
                |root, thumbnail| root.child(thumbnail),
            )
        }
    }

    #[gpui_kit::test]
    fn image_candidate_renders_thumbnail_and_preview_trigger_while_text_has_no_image_frame(
        cx: &mut TestAppContext,
    ) {
        install_test_theme(cx);
        let node = SymbolId::parse("shot").expect("node");
        let task = TaskId::new();
        let image_take = CandidateTakeId::new(task.clone(), 0);
        let (_, image_window) = cx.add_window_view(|_, _| ThumbnailHost {
            node: node.clone(),
            take_id: image_take.clone(),
            preview: CandidateTakePreview::media(MediaType::Image, "image/png", 2048),
            media_path: Some("media/outputs/frame.png".to_owned()),
            extraction: None,
        });
        image_window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        image_window.run_until_parked();
        image_window.update(|window, cx| {
            window.render_frame(cx);
            let preview_id = format!("candidate-preview-{}-{}", node.as_str(), image_take);
            let trigger = window.find(preview_id);
            assert_eq!(trigger.role(), Some(Role::Button));
            assert!(trigger.bounds().size.width > px(0.));
            assert!(trigger.bounds().size.height > px(0.));
        });

        let text_take = CandidateTakeId::new(task, 1);
        let (_, text_window) = cx.add_window_view(|_, _| ThumbnailHost {
            node: node.clone(),
            take_id: text_take.clone(),
            preview: CandidateTakePreview::text(12, "a short excerpt"),
            media_path: None,
            extraction: None,
        });
        text_window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        text_window.run_until_parked();
        text_window.update(|window, cx| {
            window.render_frame(cx);
            let preview_id = format!("candidate-preview-{}-{}", node.as_str(), text_take);
            assert!(window.try_find(preview_id).is_none());
        });
    }

    #[gpui_kit::test]
    fn video_candidate_requests_extraction_and_renders_poster_then_falls_back_without_poster(
        cx: &mut TestAppContext,
    ) {
        install_test_theme(cx);
        let (_, fake) = cx.update(crate::design::media::playback::test_support::install);
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("clip.mp4");
        std::fs::write(&path, b"video-fixture").expect("fixture");
        let extraction = cx.update(|cx| ExtractionService::ensure(cx, None));
        let node = SymbolId::parse("shot").expect("node");
        let task = TaskId::new();
        let take_id = CandidateTakeId::new(task.clone(), 0);
        let video_item = MediaItem::new(
            media_item_element_id(&node, &take_id),
            "clip.mp4",
            app::AssetType::Video,
            MediaSource::LocalFile(path),
        );
        let owner = SharedString::from("candidate-strip-test");
        cx.update(|cx| {
            extraction.update(cx, |extraction, cx| {
                request_video_posters(extraction, &owner, std::slice::from_ref(&video_item), cx);
            });
        });
        cx.run_until_parked();
        let extraction_ids = fake.extraction_ids();
        assert_eq!(
            extraction_ids.len(),
            2,
            "video metadata and poster are requested"
        );
        let (_, window) = cx.add_window_view(|_, _| ThumbnailHost {
            node: node.clone(),
            take_id: take_id.clone(),
            preview: CandidateTakePreview::media(MediaType::Video, "video/mp4", 2048),
            media_path: Some("media/outputs/clip.mp4".to_owned()),
            extraction: Some((extraction.clone(), video_item.clone())),
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let loading = t!("settings.editor.loading").into_owned();
            assert!(window.try_find_by_label(&loading).is_some());
            let play_id = format!("candidate-video-play-{}-{}", node.as_str(), take_id);
            assert!(window.try_find(play_id).is_some());
        });
        fake.complete_extraction(
            extraction_ids[0],
            Ok(app::playback::ExtractionResult::Metadata(
                crate::design::media::playback::test_support::metadata(Some(Duration::from_secs(
                    5,
                ))),
            )),
        );
        window.run_until_parked();
        let poster_ids = fake.extraction_ids();
        assert_eq!(poster_ids.len(), 1, "the poster should remain queued");
        fake.complete_extraction(
            poster_ids[0],
            Ok(app::playback::ExtractionResult::Poster(
                Duration::ZERO,
                app::playback::BgraFrame::new(
                    app::playback::PixelSize(6, 4),
                    vec![24u8; 6 * 4 * 4],
                )
                .expect("poster frame"),
            )),
        );
        window.run_until_parked();
        assert!(window.update(|_, cx| extraction.read(cx).poster(&video_item).is_some()));
        window.update(|window, cx| {
            window.render_frame(cx);
            let loading = t!("settings.editor.loading").into_owned();
            assert!(window.try_find_by_label(&loading).is_none());
            let duration = crate::format::media_duration(Duration::from_secs(5));
            assert!(window.try_find_by_label(&duration).is_some());
            let play_id = format!("candidate-video-play-{}-{}", node.as_str(), take_id);
            assert!(window.try_find(play_id).is_some());
            let fallback = t!("media.type.video").into_owned();
            assert!(window.try_find_by_label(&fallback).is_none());
        });

        let failed_take = CandidateTakeId::new(task, 1);
        let failed_path = directory.path().join("failed.mp4");
        std::fs::write(&failed_path, b"failed-fixture").expect("fixture");
        let failed_item = MediaItem::new(
            media_item_element_id(&node, &failed_take),
            "failed.mp4",
            app::AssetType::Video,
            MediaSource::LocalFile(failed_path),
        );
        cx.update(|cx| {
            extraction.update(cx, |extraction, cx| {
                request_video_posters(
                    extraction,
                    &owner,
                    std::slice::from_ref(&failed_item),
                    cx,
                );
            });
        });
        cx.run_until_parked();
        let failed_ids = fake.extraction_ids();
        assert_eq!(failed_ids.len(), 2);
        for id in failed_ids {
            fake.complete_extraction(id, Err(app::playback::PlaybackError::CorruptMedia));
        }
        cx.run_until_parked();
        assert!(cx.update(|cx| extraction.read(cx).poster_failed(&failed_item)));
        let (_, failed_window) = cx.add_window_view(|_, _| ThumbnailHost {
            node: node.clone(),
            take_id: failed_take.clone(),
            preview: CandidateTakePreview::media(MediaType::Video, "video/mp4", 2048),
            media_path: Some("media/outputs/failed.mp4".to_owned()),
            extraction: Some((extraction.clone(), failed_item.clone())),
        });
        failed_window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        failed_window.run_until_parked();
        failed_window.update(|window, cx| {
            window.render_frame(cx);
            let fallback = t!("media.type.video").into_owned();
            assert!(window.try_find_by_label(&fallback).is_some());
            let play_id = format!("candidate-video-play-{}-{}", node.as_str(), failed_take);
            assert!(window.try_find(play_id).is_none());
        });
    }

    struct MetadataHost {
        take: app::CandidateTake,
        now: i64,
    }

    impl Render for MetadataHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.global::<AppTheme>().clone();
            div().size(px(320.)).child(candidate_metadata(
                candidate_cost(&self.take),
                candidate_trash_days(&self.take, self.now),
                self.take.is_adopted(),
                &theme,
                cx,
            ))
        }
    }

    #[gpui_kit::test]
    fn adopted_candidate_hides_trash_countdown_shows_badge_and_previews_output_path(
        cx: &mut TestAppContext,
    ) {
        install_test_theme(cx);
        let node = app::NodeKey::global(SymbolId::parse("shot").expect("node"));
        let task = TaskId::new();
        let project = ProjectId::new();
        let now = 1_700_000_000_000;
        let expiry = now + 3 * DAY_MILLISECONDS;
        let pending_take = app::CandidateTake::new(
            CandidateTakeId::new(task.clone(), 0),
            project.clone(),
            node.clone(),
            CandidateTakePreview::media(MediaType::Image, "image/png", 2048),
            0,
        )
        .with_media_path(".openflow/trash/files/trash-id/shot.png")
        .with_trash_expiry(expiry);
        assert!(!pending_take.is_adopted());
        assert_eq!(pending_take.trash_expires_at_milliseconds(), Some(expiry));
        assert_eq!(candidate_trash_days(&pending_take, now), Some(3));

        let adopted_take = app::CandidateTake::new(
            CandidateTakeId::new(task, 1),
            project,
            node,
            CandidateTakePreview::media(MediaType::Image, "image/png", 2048),
            0,
        )
        .with_media_path("media/outputs/shot-0123456789ab.png")
        .with_trash_expiry(expiry)
        .with_adopted(true);
        assert!(adopted_take.is_adopted());
        assert_eq!(adopted_take.trash_expires_at_milliseconds(), None);
        assert_eq!(candidate_trash_days(&adopted_take, now), None);
        let media = candidate_media_source(adopted_take.preview(), adopted_take.media_path())
            .expect("adopted media source");
        assert_eq!(media.asset_type, app::AssetType::Image);
        match media.source {
            MediaSource::ProjectFile(path) => {
                assert_eq!(path.as_str(), "media/outputs/shot-0123456789ab.png");
            }
            other => panic!("expected project file, got {other:?}"),
        }
        let preview_item = preview_media_item(adopted_take.node().id(), &adopted_take, now)
            .expect("adopted preview item");
        assert!(matches!(
            preview_item.source(),
            MediaSource::ProjectFile(path) if path.as_str() == "media/outputs/shot-0123456789ab.png"
        ));

        let (_, window) = cx.add_window_view(|_, _| MetadataHost {
            take: adopted_take,
            now,
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let adopted_label = t!("node.run_bar.outcome.adopted").into_owned();
            assert!(window.try_find_by_label(&adopted_label).is_some());
            let trash_days_label =
                t!("node.candidate.trash_days", days = crate::format::integer(3)).into_owned();
            assert!(window.try_find_by_label(&trash_days_label).is_none());
        });
    }

    #[test]
    fn candidate_media_source_maps_types_and_falls_back_to_missing_placeholder() {
        let image = CandidateTakePreview::media(MediaType::Image, "image/png", 1024);
        let mapped =
            candidate_media_source(&image, Some("media/outputs/frame.png")).expect("image source");
        assert_eq!(mapped.asset_type, app::AssetType::Image);
        match mapped.source {
            MediaSource::ProjectFile(path) => assert_eq!(path.as_str(), "media/outputs/frame.png"),
            other => panic!("expected project file, got {other:?}"),
        }
        for (media_type, expected) in [
            (MediaType::Video, app::AssetType::Video),
            (MediaType::Audio, app::AssetType::Audio),
        ] {
            let preview = CandidateTakePreview::media(media_type, "application/octet-stream", 10);
            let mapped = candidate_media_source(&preview, Some("media/outputs/clip.bin"))
                .expect("media source");
            assert_eq!(mapped.asset_type, expected);
            assert!(mapped.is_previewable());
        }
        let missing = candidate_media_source(&image, None).expect("missing source");
        assert_eq!(
            missing.source,
            MediaSource::Placeholder(MediaState::Missing)
        );
        assert!(!missing.is_previewable());
        let invalid =
            candidate_media_source(&image, Some("../outside.png")).expect("invalid path source");
        assert_eq!(
            invalid.source,
            MediaSource::Placeholder(MediaState::Missing)
        );
        assert!(!invalid.is_previewable());
        let text = CandidateTakePreview::text(12, "a short excerpt");
        assert!(candidate_media_source(&text, Some("media/outputs/frame.png")).is_none());
    }

    #[test]
    fn preview_items_and_compare_pairs_handle_mixed_candidates() {
        let node = SymbolId::parse("shot").expect("node");
        let task = TaskId::new();
        let image_preview = CandidateTakePreview::media(MediaType::Image, "image/png", 2048);
        let text_preview = CandidateTakePreview::text(12, "a short excerpt");
        let make = |index: usize, preview: &CandidateTakePreview, path: Option<&str>| {
            preview_image(
                &node,
                index,
                &CandidateTakeId::new(task.clone(), index as u32),
                preview,
                path,
                SharedString::from(format!("take-{index}")),
            )
        };
        let empty: Vec<PreviewImage> = Vec::new();
        assert!(preview_target(empty.clone(), 0).is_none());
        assert_eq!(compare_pair_indices(&empty, 0), None);

        let single = make(0, &image_preview, Some("media/outputs/one.png"))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].item.asset_type(), app::AssetType::Image);
        assert!(matches!(
            single[0].item.source(),
            MediaSource::ProjectFile(_)
        ));
        assert_eq!(compare_pair_indices(&single, 0), None);
        let target = preview_target(single.clone(), 0).expect("selected image target");
        assert_eq!(target.items.len(), 1);
        assert_eq!(target.index, 0);
        assert_eq!(target.item_id, single[0].item.id().clone());

        let mixed = vec![
            make(0, &text_preview, None),
            make(1, &image_preview, Some("media/outputs/one.png")),
            make(2, &image_preview, None),
            make(3, &image_preview, Some("../outside.png")),
            make(4, &image_preview, Some("media/outputs/two.png")),
            make(5, &image_preview, Some("media/outputs/three.png")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        assert_eq!(mixed.len(), 3);
        assert_eq!(
            mixed
                .iter()
                .map(|image| image.candidate_index)
                .collect::<Vec<_>>(),
            vec![1, 4, 5]
        );
        assert_eq!(compare_pair_indices(&mixed, 1), Some((0, 1)));
        assert_eq!(compare_pair_indices(&mixed, 4), Some((1, 2)));
        assert_eq!(compare_pair_indices(&mixed, 5), Some((2, 1)));
        assert_eq!(compare_pair_indices(&mixed, 0), Some((0, 1)));
        assert_eq!(compare_pair_indices(&mixed, 2), Some((0, 1)));
        assert!(preview_target(mixed.clone(), 0).is_none());
        assert!(preview_target(mixed.clone(), 2).is_none());
        let target = preview_target(mixed, 4).expect("selected middle image target");
        assert_eq!(target.items.len(), 3);
        assert_eq!(target.index, 1);
        assert_eq!(target.item_id, target.items[1].id().clone());

        let video_preview = CandidateTakePreview::media(MediaType::Video, "video/mp4", 4096);
        let audio_preview = CandidateTakePreview::media(MediaType::Audio, "audio/wav", 4096);
        let project = ProjectId::new();
        let node_key = app::NodeKey::global(node.clone());
        let take = |index: usize, preview: &CandidateTakePreview, path: &str| {
            app::CandidateTake::new(
                CandidateTakeId::new(task.clone(), index as u32),
                project.clone(),
                node_key.clone(),
                preview.clone(),
                0,
            )
            .with_media_path(path)
        };
        let takes = vec![
            take(0, &video_preview, "media/outputs/clip.mp4"),
            take(1, &image_preview, "media/outputs/one.png"),
            take(2, &audio_preview, "media/outputs/sound.wav"),
        ];
        let videos = preview_videos(&takes, &node, 0);
        assert_eq!(videos.len(), 1);
        assert_eq!(videos[0].candidate_index, 0);
        assert_eq!(videos[0].item.asset_type(), app::AssetType::Video);
        let images = preview_images(&takes, &node, 0);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].candidate_index, 1);
        assert!(preview_image(
            &node,
            0,
            &CandidateTakeId::new(task, 0),
            &video_preview,
            Some("media/outputs/clip.mp4"),
            SharedString::from("clip"),
        )
        .is_none());
    }

    #[test]
    fn candidate_strip_switches_to_running_while_generating_and_back_to_awaiting_choice() {
        assert_eq!(
            candidate_strip_phase(true, false),
            CandidateStripPhase::Running
        );
        assert_eq!(
            candidate_strip_phase(true, true),
            CandidateStripPhase::Running
        );
        assert_eq!(
            candidate_strip_phase(false, true),
            CandidateStripPhase::AwaitingChoice
        );
        assert_eq!(
            candidate_strip_phase(false, false),
            CandidateStripPhase::Idle
        );
    }

    #[test]
    fn compact_candidate_layout_switches_cards_to_short_wide_rows() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let regular_card_width = candidate_card_width(&theme, false);
        let compact_card_width = candidate_card_width(&theme, true);
        let regular_thumbnail = candidate_thumbnail_size(&theme, false);
        let compact_thumbnail = candidate_thumbnail_size(&theme, true);
        assert!(!compact_candidate_layout(
            px(1080.),
            Some(compact_card_width),
            &theme
        ));
        assert!(compact_candidate_layout(
            px(800.),
            Some(compact_card_width),
            &theme
        ));
        assert!(compact_candidate_layout(
            px(700.),
            Some(compact_card_width),
            &theme
        ));
        assert!(compact_candidate_layout(px(700.), None, &theme));
        assert!(!compact_candidate_layout(
            px(700.),
            Some(compact_card_width - px(1.)),
            &theme
        ));
        assert!(compact_card_width > regular_card_width);
        assert!(compact_thumbnail.height < regular_thumbnail.height);
        assert!(compact_thumbnail.width < regular_thumbnail.width);
        assert_eq!(
            candidate_card_padding(&theme, true),
            theme.style.space.control_gap * 0.5
        );
        assert_eq!(
            candidate_card_padding(&theme, false),
            theme.style.space.panel_padding
        );
    }

    #[test]
    fn media_card_spec_label_is_concise() {
        let preview = CandidateTakePreview::media(MediaType::Image, "image/png", 1_700_000);
        let label = candidate_spec_label(&preview).to_string();
        assert!(label.starts_with("PNG · "), "{label}");
        assert!(!label.contains("Image"), "{label}");
    }
}
