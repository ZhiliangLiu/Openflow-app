extern crate gpui_kit as gpui;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::{AssetPath, AssetType, WorkspacePath};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Point, RenderOnce, SharedString, Size as GeometrySize,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, Window,
    div, img, px,
};
use rust_i18n::t;
use theme::{AppTheme, MediaBackdrop, TypographyRole};

use super::cache::{ImageMetadata, ThumbnailPresentation};
use crate::design::icons::{Concept, asset_type, concept};
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

const DEFAULT_ASPECT: f32 = 1.;
const EXTREME_RATIO: f32 = 3.;
const CHECKER_CELL: f32 = 8.;
const VIEWER_CHECKER_CELL: f32 = 12.;
const FULL_BLEED_ASPECT_TOLERANCE: f32 = 0.001;
const EXPOSURE: Duration = Duration::new(0, 100_000_000);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaFit {
    Cover,
    #[default]
    Contain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaState {
    Loading,
    Ready,
    PosterUnavailable,
    Broken,
    Missing,
    Unsupported(SharedString),
    TooLarge,
    NoPermission,
    RemoteBlocked,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaSource {
    Asset(AssetPath),
    ProjectFile(WorkspacePath),
    LocalFile(PathBuf),
    Encoded(Arc<[u8]>),
    Placeholder(MediaState),
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaBadge {
    Duration(Duration),
    CroppedWide,
    CroppedTall,
    Type(AssetType),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevealTarget {
    Asset(AssetPath),
    ProjectFile(WorkspacePath),
}

#[derive(Clone, Debug, Default)]
pub struct MediaMetadata {
    pub(crate) image: Option<ImageMetadata>,
    pub(crate) duration: Option<Duration>,
    pub(crate) bytes: Option<u64>,
    pub(crate) modified_ms: Option<u64>,
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) format: Option<SharedString>,
    pub(crate) frame_rate: Option<f64>,
    pub(crate) codec: Option<SharedString>,
    pub(crate) sample_rate: Option<u32>,
    pub(crate) channels: Option<u32>,
}

impl MediaMetadata {
    pub fn image(mut self, image: ImageMetadata) -> Self {
        self.image = Some(image);
        self
    }

    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    pub fn bytes(mut self, bytes: u64) -> Self {
        self.bytes = Some(bytes);
        self
    }

    pub fn modified_ms(mut self, modified: u64) -> Self {
        self.modified_ms = Some(modified);
        self
    }

    pub fn dimensions(mut self, width: u32, height: u32) -> Self {
        self.dimensions = Some((width, height));
        self
    }

    pub fn format(mut self, format: impl Into<SharedString>) -> Self {
        self.format = Some(format.into());
        self
    }

    pub fn frame_rate(mut self, rate: f64) -> Self {
        self.frame_rate = Some(rate);
        self
    }

    pub fn codec(mut self, codec: impl Into<SharedString>) -> Self {
        self.codec = Some(codec.into());
        self
    }

    pub fn sample_rate(mut self, hertz: u32) -> Self {
        self.sample_rate = Some(hertz);
        self
    }

    pub fn channels(mut self, count: u32) -> Self {
        self.channels = Some(count);
        self
    }
}

#[derive(Clone, Debug)]
pub struct MediaItem {
    id: ElementId,
    label: SharedString,
    asset_type: AssetType,
    source: MediaSource,
    revision: u64,
    metadata: MediaMetadata,
    focal: Option<Point<f32>>,
    reveal: Option<RevealTarget>,
}

impl MediaItem {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        asset_type: AssetType,
        source: MediaSource,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            asset_type,
            source,
            revision: 0,
            metadata: MediaMetadata::default(),
            focal: None,
            reveal: None,
        }
    }

    pub(crate) fn labeled(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    pub fn metadata(mut self, metadata: MediaMetadata) -> Self {
        self.metadata = metadata;
        self
    }

    pub fn focal(mut self, focal: Option<Point<f32>>) -> Self {
        self.focal = focal;
        self
    }

    pub fn reveal_target(mut self, target: RevealTarget) -> Self {
        self.reveal = Some(target);
        self
    }

    pub fn id(&self) -> &ElementId {
        &self.id
    }

    pub fn label(&self) -> &SharedString {
        &self.label
    }

    pub fn asset_type(&self) -> AssetType {
        self.asset_type
    }

    pub fn source(&self) -> &MediaSource {
        &self.source
    }

    pub fn revision_tag(&self) -> u64 {
        self.revision
    }

    pub fn metadata_ref(&self) -> &MediaMetadata {
        &self.metadata
    }

    pub fn focal_point(&self) -> Option<Point<f32>> {
        self.focal
    }

    pub fn reveal(&self) -> Option<&RevealTarget> {
        self.reveal.as_ref()
    }
}

impl MediaSource {
    pub fn placeholder_state(&self) -> MediaState {
        match self {
            Self::Placeholder(state) => state.clone(),
            Self::Encoded(bytes) if bytes.is_empty() => MediaState::Broken,
            Self::Encoded(_) | Self::Asset(_) | Self::ProjectFile(_) | Self::LocalFile(_) => {
                MediaState::Loading
            }
        }
    }
}

pub(crate) fn type_label(asset_type: AssetType) -> SharedString {
    match asset_type {
        AssetType::Directory => t!("media.type.directory"),
        AssetType::Image => t!("media.type.image"),
        AssetType::Video => t!("media.type.video"),
        AssetType::Audio => t!("media.type.audio"),
        AssetType::Document => t!("media.type.document"),
        AssetType::Model3d => t!("media.type.model3d"),
        _ => t!("media.type.other"),
    }
    .into_owned()
    .into()
}

fn state_copy(state: &MediaState, asset_type: AssetType) -> Option<SharedString> {
    let copy = match state {
        MediaState::Broken => t!("media.frame.broken"),
        MediaState::PosterUnavailable => return Some(type_label(asset_type)),
        MediaState::Missing => t!("media.frame.missing"),
        MediaState::Unsupported(_) => t!("media.frame.unsupported"),
        MediaState::TooLarge => t!("media.frame.too_large"),
        MediaState::NoPermission => t!("media.frame.no_permission"),
        MediaState::RemoteBlocked => t!("media.frame.remote_blocked"),
        MediaState::Loading | MediaState::Ready => return None,
    };
    Some(copy.into_owned().into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThumbnailChrome {
    dashed: bool,
}

fn thumbnail_chrome(state: &MediaState) -> ThumbnailChrome {
    match state {
        MediaState::Missing => ThumbnailChrome { dashed: true },
        MediaState::Loading
        | MediaState::Ready
        | MediaState::PosterUnavailable
        | MediaState::Broken
        | MediaState::Unsupported(_)
        | MediaState::TooLarge
        | MediaState::NoPermission
        | MediaState::RemoteBlocked => ThumbnailChrome { dashed: false },
    }
}

pub(crate) fn normalized_aspect(aspect: Option<f32>) -> f32 {
    match aspect {
        Some(value) if value.is_finite() && value > 0. => value,
        _ => DEFAULT_ASPECT,
    }
}

pub(crate) fn extreme_badge(aspect: f32) -> Option<MediaBadge> {
    if !aspect.is_finite() || aspect <= 0. {
        return None;
    }
    if aspect > EXTREME_RATIO {
        Some(MediaBadge::CroppedWide)
    } else if aspect < 1. / EXTREME_RATIO {
        Some(MediaBadge::CroppedTall)
    } else {
        None
    }
}

pub(crate) fn focal_cover_plane(
    viewport: GeometrySize<Pixels>,
    image: GeometrySize<Pixels>,
    focal: Option<Point<f32>>,
) -> (GeometrySize<Pixels>, Point<Pixels>) {
    if image.width <= px(0.) || image.height <= px(0.) {
        return (viewport, Point::default());
    }
    let scale = (viewport.width / image.width)
        .max(viewport.height / image.height)
        .max(0.);
    let width = image.width * scale;
    let height = image.height * scale;
    let focal = focal
        .filter(|point| point.x.is_finite() && point.y.is_finite())
        .unwrap_or(Point { x: 0.5, y: 0.5 });
    (
        GeometrySize { width, height },
        Point {
            x: (viewport.width - width) * focal.x.clamp(0., 1.),
            y: (viewport.height - height) * focal.y.clamp(0., 1.),
        },
    )
}

fn frame_radius(theme: &AppTheme, filmstrip: bool, viewer: bool) -> Pixels {
    if viewer {
        px(0.)
    } else if filmstrip {
        theme.style.radius.xs
    } else {
        theme.style.radius.sm
    }
}

fn painted_image_radius(
    radius: Pixels,
    fit: MediaFit,
    frame_aspect: f32,
    image_aspect: Option<f32>,
) -> Pixels {
    let fills_frame = match fit {
        MediaFit::Cover => true,
        MediaFit::Contain => image_aspect.is_some_and(|image_aspect| {
            frame_aspect.is_finite()
                && frame_aspect > 0.
                && (image_aspect / frame_aspect - 1.).abs() <= FULL_BLEED_ASPECT_TOLERANCE
        }),
    };
    if fills_frame { radius } else { px(0.) }
}

fn state_icon(theme: &AppTheme, kind: AssetType, state: &MediaState) -> Option<AnyElement> {
    let name = match state {
        MediaState::Broken => concept(Concept::Image),
        MediaState::PosterUnavailable | MediaState::Loading => asset_type(kind).0,
        MediaState::Missing => concept(Concept::Image),
        MediaState::NoPermission => concept(Concept::Retry),
        MediaState::RemoteBlocked => concept(Concept::Image),
        MediaState::Unsupported(_) => asset_type(kind).0,
        MediaState::TooLarge => concept(Concept::Image),
        MediaState::Ready => return None,
    };
    Some(
        gpui::component::Icon::new(name)
            .size(px(16.))
            .text_color(theme.colors.text.muted)
            .into_any_element(),
    )
}

#[derive(IntoElement)]
pub struct MediaFrame {
    id: ElementId,
    source: MediaSource,
    asset_type: AssetType,
    fit: MediaFit,
    aspect: Option<f32>,
    focal: Option<Point<f32>>,
    badges: Vec<MediaBadge>,
    state: Option<MediaState>,
    presentation: Option<ThumbnailPresentation>,
    backdrop: Option<MediaBackdrop>,
    filmstrip: bool,
    viewer: bool,
    paint_size: Option<GeometrySize<Pixels>>,
    corner_radius: Option<Pixels>,
    fill_container: bool,
    show_state_icon: bool,
    show_state_copy: bool,
}

impl MediaFrame {
    pub fn new(id: impl Into<ElementId>, source: MediaSource) -> Self {
        Self {
            id: id.into(),
            source,
            asset_type: AssetType::Image,
            fit: MediaFit::default(),
            aspect: None,
            focal: None,
            badges: Vec::new(),
            state: None,
            presentation: None,
            backdrop: None,
            filmstrip: false,
            viewer: false,
            paint_size: None,
            corner_radius: None,
            fill_container: false,
            show_state_icon: true,
            show_state_copy: true,
        }
    }

    pub fn asset_type(mut self, asset_type: AssetType) -> Self {
        self.asset_type = asset_type;
        self
    }

    pub fn fit(mut self, fit: MediaFit) -> Self {
        self.fit = fit;
        self
    }

    pub fn aspect(mut self, aspect: Option<f32>) -> Self {
        self.aspect = aspect;
        self
    }

    pub fn focal(mut self, focal: Option<Point<f32>>) -> Self {
        self.focal = focal;
        self
    }

    pub fn badge(mut self, badge: MediaBadge) -> Self {
        self.badges.push(badge);
        self
    }

    pub fn state(mut self, state: MediaState) -> Self {
        self.state = Some(state);
        self
    }

    pub fn presentation(mut self, presentation: ThumbnailPresentation) -> Self {
        self.presentation = Some(presentation);
        self
    }

    pub fn backdrop(mut self, backdrop: MediaBackdrop) -> Self {
        self.backdrop = Some(backdrop);
        self
    }

    pub fn filmstrip(mut self, filmstrip: bool) -> Self {
        self.filmstrip = filmstrip;
        self
    }

    pub fn viewer(mut self, viewer: bool) -> Self {
        self.viewer = viewer;
        self
    }

    pub fn paint_size(mut self, size: Option<GeometrySize<Pixels>>) -> Self {
        self.paint_size = size;
        self
    }

    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.corner_radius = Some(radius);
        self
    }

    pub fn fill_container(mut self) -> Self {
        self.fill_container = true;
        self
    }

    pub fn show_state_icon(mut self, show: bool) -> Self {
        self.show_state_icon = show;
        self
    }

    pub fn show_state_copy(mut self, show: bool) -> Self {
        self.show_state_copy = show;
        self
    }
}

impl RenderOnce for MediaFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let radius = self
            .corner_radius
            .unwrap_or_else(|| frame_radius(&theme, self.filmstrip, self.viewer));
        let presentation = self.presentation.clone();
        let source_state = self.source.placeholder_state();
        let state = presentation
            .as_ref()
            .map(|presentation| presentation.state().clone())
            .or(self.state)
            .unwrap_or(source_state);
        let image = presentation
            .as_ref()
            .and_then(|presentation| presentation.image().cloned());
        let state = if state == MediaState::Ready && image.is_none() {
            default_placeholder(self.asset_type)
        } else {
            state
        };
        let metadata = presentation
            .as_ref()
            .and_then(|presentation| presentation.image_metadata().cloned());
        let alpha = metadata.as_ref().is_some_and(ImageMetadata::has_alpha);
        let aspect = normalized_aspect(self.aspect);
        let paint_size = self.paint_size;
        let frame_aspect = paint_size
            .filter(|size| size.width > px(0.) && size.height > px(0.))
            .map_or(aspect, |size| size.width.as_f32() / size.height.as_f32());
        let viewer = self.viewer;
        let small = paint_size.is_some_and(|size| size.width < px(80.) || size.height < px(56.))
            || self.filmstrip;
        let base = match self.backdrop {
            Some(backdrop) => theme.media_backdrop(backdrop),
            None => theme.media_checker_base(),
        };
        let checker_cell = if viewer {
            VIEWER_CHECKER_CELL
        } else {
            CHECKER_CELL
        };
        let mut badges = self.badges.clone();
        let source_aspect = metadata.as_ref().map(|metadata| {
            let (width, height) = metadata.dimensions();
            width as f32 / height.max(1) as f32
        });
        let image_radius = painted_image_radius(radius, self.fit, frame_aspect, source_aspect);
        let suppress_extreme = badges.iter().any(|badge| {
            matches!(
                badge,
                MediaBadge::Duration(_) | MediaBadge::CroppedWide | MediaBadge::CroppedTall
            )
        });
        if !suppress_extreme
            && self.fit == MediaFit::Cover
            && let Some(badge) = extreme_badge(source_aspect.unwrap_or(aspect))
        {
            badges.push(badge);
        }
        let state_copy = state_copy(&state, self.asset_type);
        let chrome = thumbnail_chrome(&state);
        let bordered = image.is_none() || chrome.dashed;
        let icon = if self.show_state_icon && image.is_none() {
            state_icon(&theme, self.asset_type, &state)
        } else {
            None
        };
        let target_opacity = if image.is_some() { 1. } else { 0. };
        let fade = reveal_fade(presentation.as_ref(), image.is_some(), window);
        let opacity = motion::transition(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "fade".into()),
            target_opacity,
            if fade {
                MotionDuration::Fast
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Enter,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let focal_plane = paint_size.zip(metadata.as_ref().and_then(ImageMetadata::oriented_size));
        let mut frame = div()
            .id(self.id.clone())
            .test_support()
            .relative()
            .overflow_hidden()
            .rounded(radius)
            .bg(base)
            .when(bordered, |frame| frame.border(theme.style.border.width))
            .when(chrome.dashed, |frame| frame.border_dashed())
            .border_color(if chrome.dashed {
                theme.colors.border.default
            } else {
                theme.colors.border.subtle
            })
            .when(alpha && image.is_some(), |frame| {
                frame.bg(theme.media_checker(checker_cell))
            });
        frame = if self.fill_container {
            frame.w_full().h_full()
        } else if let Some(size) = paint_size {
            frame.w(size.width).h(size.height)
        } else {
            frame.w_full().aspect_ratio(aspect)
        };
        let mut plane = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity);
        let focal = self.focal.filter(|focal| {
            focal.x.is_finite()
                && focal.y.is_finite()
                && ((focal.x - 0.5).abs() > f32::EPSILON || (focal.y - 0.5).abs() > f32::EPSILON)
        });
        if let Some(image) = image {
            if let Some((viewport, image_size)) = focal_plane
                && self.fit == MediaFit::Cover
                && let Some(focal) = focal
            {
                let (size, offset) = focal_cover_plane(viewport, image_size, Some(focal));
                plane = plane.child(
                    div()
                        .absolute()
                        .left(offset.x)
                        .top(offset.y)
                        .w(size.width)
                        .h(size.height)
                        .child(
                            img(image)
                                .size_full()
                                .object_fit(ObjectFit::Fill)
                                .rounded(image_radius),
                        ),
                );
            } else {
                plane = plane.child(
                    img(image)
                        .size_full()
                        .object_fit(match self.fit {
                            MediaFit::Cover => ObjectFit::Cover,
                            MediaFit::Contain => ObjectFit::Contain,
                        })
                        .rounded(image_radius),
                );
            }
        }
        frame = frame.child(plane);
        if let Some(icon) = icon {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            );
        }
        if let Some(label) = state_copy.clone().or_else(|| {
            (state == MediaState::Loading)
                .then(|| SharedString::from(t!("settings.editor.loading").into_owned()))
        }) {
            frame = frame.role(gpui::Role::Image).aria_label(label);
        }
        if self.show_state_copy
            && small
            && let Some(copy) = state_copy.clone()
        {
            frame = frame.tooltip(move |window, cx| {
                gpui::component::tooltip::Tooltip::new(copy.clone()).build(window, cx)
            });
        }
        if self.show_state_copy
            && !small
            && let Some(copy) = state_copy
        {
            frame = frame.child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .p(theme.style.space.control_gap)
                    .bg(theme.scrim_soft())
                    .rounded_bl(radius)
                    .rounded_br(radius)
                    .text_color(theme.colors.text.secondary)
                    .child(
                        crate::design::typography(
                            div(),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                        .child(copy),
                    ),
            );
        }
        for badge in badges {
            frame = frame.child(badge_element(&theme, &self.id, badge, cx));
        }
        frame
    }
}

fn reveal_fade(
    presentation: Option<&ThumbnailPresentation>,
    has_image: bool,
    window: &Window,
) -> bool {
    if !has_image || !window.is_window_active() {
        return false;
    }
    let Some(presentation) = presentation else {
        return false;
    };
    let (Some(visible_since), Some(ready_at)) =
        (presentation.visible_since(), presentation.ready_at())
    else {
        return false;
    };
    ready_at.saturating_duration_since(visible_since) >= EXPOSURE
}

fn badge_key(badge: &MediaBadge) -> &'static str {
    match badge {
        MediaBadge::Duration(_) => "duration",
        MediaBadge::CroppedWide => "cropped-wide",
        MediaBadge::CroppedTall => "cropped-tall",
        MediaBadge::Type(_) => "type",
    }
}

fn badge_element(theme: &AppTheme, frame: &ElementId, badge: MediaBadge, cx: &App) -> AnyElement {
    let key = badge_key(&badge);
    let is_type = matches!(&badge, MediaBadge::Type(_));
    let (content, label, raised) = match badge {
        MediaBadge::Duration(duration) => {
            let text = crate::format::media_duration(duration);
            (text.clone(), text, true)
        }
        MediaBadge::CroppedWide => (
            "↔".to_owned(),
            t!("media.frame.crop_wide").into_owned(),
            false,
        ),
        MediaBadge::CroppedTall => (
            "↕".to_owned(),
            t!("media.frame.crop_tall").into_owned(),
            false,
        ),
        MediaBadge::Type(kind) => {
            let label = type_label(kind).to_string();
            (label.clone(), label, false)
        }
    };
    let (background, foreground) = if raised {
        (theme.colors.surface.scrim, theme.colors.text.primary)
    } else {
        (
            theme.state_layer(theme.colors.surface.raised, theme::Interaction::Rest),
            theme.colors.text.secondary,
        )
    };
    let child = match badge {
        MediaBadge::Type(kind) => {
            let (icon, category) = asset_type(kind);
            let icon_color = category.map_or(theme.colors.text.secondary, |category| {
                theme.category(category)
            });
            div()
                .flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    gpui::component::Icon::new(icon)
                        .size(px(12.))
                        .text_color(icon_color),
                )
                .child(
                    crate::design::typography(
                        div(),
                        TypographyRole::Metadata,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(label.clone())),
                )
                .into_any_element()
        }
        MediaBadge::Duration(_) | MediaBadge::CroppedWide | MediaBadge::CroppedTall => {
            crate::design::typography(
                div(),
                TypographyRole::Metadata,
                theme.style.default_size,
                cx,
            )
            .child(SharedString::from(content))
            .into_any_element()
        }
    };
    div()
        .id(ElementId::NamedChild(
            Arc::new(frame.clone()),
            format!("badge-{key}").into(),
        ))
        .test_support()
        .absolute()
        .bottom(px(2.))
        .when(is_type, |element| element.left(px(2.)))
        .when(!is_type, |element| element.right(px(2.)))
        .px(px(4.))
        .py(px(1.))
        .rounded(theme.style.radius.xs)
        .bg(background)
        .text_color(foreground)
        .aria_label(label)
        .child(child)
        .into_any_element()
}

pub(crate) fn default_placeholder(asset_type: AssetType) -> MediaState {
    match asset_type {
        AssetType::Image => MediaState::Loading,
        _ => MediaState::PosterUnavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::test::TestWindowExt as _;
    use gpui::{Background, Bounds, Context, DevicePixels, Render, TestAppContext};
    use theme::{AppTheme, PaletteId, ResolvedMode, StyleTheme, ThemeRegistry};

    fn resolve_theme(style: StyleTheme) -> AppTheme {
        let registry = ThemeRegistry::with_builtins();
        let palette = registry
            .palette(&PaletteId::default())
            .expect("default palette");
        AppTheme::resolve(style, palette, ResolvedMode::Light, None)
    }

    struct FrameHost {
        radius: Pixels,
    }

    impl Render for FrameHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size(px(220.)).child(
                MediaFrame::new(
                    "frame-regression",
                    MediaSource::Placeholder(MediaState::Broken),
                )
                .state(MediaState::Broken)
                .paint_size(Some(GeometrySize {
                    width: px(160.),
                    height: px(100.),
                }))
                .corner_radius(self.radius),
            )
        }
    }

    #[gpui_kit::test]
    fn media_caption_follows_the_frame_corner_radius(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let theme = cx.update(|cx| {
                let theme = resolve_theme(style);
                theme::install(theme.clone(), cx);
                theme
            });
            for (radius, expected) in [(px(12.), px(12.)), (px(0.), px(0.))] {
                let (_, window) = cx.add_window_view(|_, _| FrameHost { radius });
                window.update(|window, cx| {
                    window.activate_window();
                    window.render_frame(cx);
                });
                window.run_until_parked();
                window.update(|window, cx| window.render_frame(cx));

                let scale = window.update(|window, _| window.scale_factor());
                let expected = expected.scale(scale);
                let square = px(0.).scale(scale);
                let quads = window.update(|window, _| crate::design::painted_quads(window));
                let scrim: Background = theme.scrim_soft().into();
                let caption = quads.iter().find(|quad| {
                    quad.background == scrim
                        && quad.corner_radii.top_left == square
                        && quad.corner_radii.top_right == square
                        && quad.corner_radii.bottom_left == expected
                        && quad.corner_radii.bottom_right == expected
                });
                assert!(
                    caption.is_some(),
                    "{style:?}: the state caption follows the frame radius {radius:?}"
                );
            }
        }
    }

    #[test]
    fn invalid_aspect_defaults_to_square() {
        assert_eq!(normalized_aspect(None), 1.);
        assert_eq!(normalized_aspect(Some(0.)), 1.);
        assert_eq!(normalized_aspect(Some(-2.)), 1.);
        assert_eq!(normalized_aspect(Some(f32::NAN)), 1.);
        assert_eq!(normalized_aspect(Some(4. / 3.)), 4. / 3.);
    }

    #[test]
    fn only_missing_thumbnails_use_the_dashed_border_and_keep_a_label() {
        assert_eq!(
            thumbnail_chrome(&MediaState::Loading),
            ThumbnailChrome { dashed: false }
        );
        assert_eq!(
            thumbnail_chrome(&MediaState::Ready),
            ThumbnailChrome { dashed: false }
        );
        assert_eq!(
            thumbnail_chrome(&MediaState::Missing),
            ThumbnailChrome { dashed: true }
        );
        assert_eq!(
            state_copy(&MediaState::Missing, AssetType::Image),
            Some(SharedString::from(t!("media.frame.missing").into_owned()))
        );
        assert_eq!(
            state_copy(&MediaState::PosterUnavailable, AssetType::Directory),
            Some(type_label(AssetType::Directory))
        );
        assert_eq!(state_copy(&MediaState::Loading, AssetType::Image), None);
    }

    #[test]
    fn extreme_aspect_badges_are_strict() {
        assert_eq!(extreme_badge(3.), None);
        assert_eq!(extreme_badge(1. / 3.), None);
        assert_eq!(extreme_badge(3.01), Some(MediaBadge::CroppedWide));
        assert_eq!(extreme_badge(0.33), Some(MediaBadge::CroppedTall));
    }

    #[test]
    fn contained_images_round_only_when_they_fill_the_frame() {
        assert_eq!(
            painted_image_radius(px(6.), MediaFit::Cover, 4. / 3., Some(0.5)),
            px(6.)
        );
        assert_eq!(
            painted_image_radius(px(6.), MediaFit::Contain, 4. / 3., Some(4. / 3.)),
            px(6.)
        );
        assert_eq!(
            painted_image_radius(px(6.), MediaFit::Contain, 4. / 3., Some(1.5)),
            px(0.)
        );
        assert_eq!(
            painted_image_radius(px(6.), MediaFit::Contain, 4. / 3., None),
            px(0.)
        );
    }

    #[test]
    fn focal_cover_plane_keeps_the_focal_point_centered() {
        let viewport = GeometrySize {
            width: px(100.),
            height: px(100.),
        };
        let image = GeometrySize {
            width: px(200.),
            height: px(100.),
        };
        let (size, offset) = focal_cover_plane(viewport, image, Some(Point { x: 1., y: 0.5 }));
        assert_eq!(size.width, px(200.));
        assert_eq!(size.height, px(100.));
        assert_eq!(offset.x, px(-100.));
        assert_eq!(offset.y, px(0.));
        let (_, center) = focal_cover_plane(viewport, image, None);
        assert_eq!(center.x, px(-50.));
        let tall = GeometrySize {
            width: px(100.),
            height: px(200.),
        };
        let (_, bottom) = focal_cover_plane(viewport, tall, Some(Point { x: 0.5, y: 1. }));
        assert_eq!(bottom.y, px(-100.));
    }

    #[test]
    fn centered_focal_cover_matches_the_pinned_cover_crop() {
        let viewport = GeometrySize {
            width: px(120.),
            height: px(80.),
        };
        let image = GeometrySize {
            width: px(4000.),
            height: px(3000.),
        };
        let (size, offset) = focal_cover_plane(viewport, image, None);
        let cover = ObjectFit::Cover.get_bounds(
            Bounds::new(
                Point {
                    x: px(0.),
                    y: px(0.),
                },
                viewport,
            ),
            GeometrySize {
                width: DevicePixels(4000),
                height: DevicePixels(3000),
            },
        );
        assert_eq!(size, cover.size);
        assert_eq!(offset, cover.origin);
    }
}
