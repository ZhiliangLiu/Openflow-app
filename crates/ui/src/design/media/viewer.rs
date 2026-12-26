extern crate gpui_kit as gpui;

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::{AppHandle, AssetType};
use gpui::base::{
    FocusTrapElement as _, Root, RootPlugin, VirtualListScrollHandle, h_virtual_list,
};
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::tooltip::Tooltip;
use gpui::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, Size as ControlSize, WindowExt as _,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, PinchEvent, Pixels, Point, Render,
    RenderImage, Role, ScrollEvent, ScrollStrategy, SharedString, Size as GeometrySize,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Task,
    TestSupportExt as _, WeakFocusHandle, Window, div, img, px,
};
use rust_i18n::t;
use theme::{AppTheme, MediaBackdrop, ResolvedMode, TypographyRole};

use super::audio::AudioPlayer;
use super::cache::{
    DecodeTier, ImageMetadata, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
    drop_if_unique,
};
use super::compare::{CompareMode, CompareState, CompareView};
use super::frame::{MediaFit, MediaFrame, MediaItem, RevealTarget};
use super::info::MediaInfo;
use super::playback::{PlaybackOrigin, PlaybackSource, resolve_source_path};
use super::video::VideoPlayer;
use crate::design::icons::{Concept, concept, status};
use crate::design::{
    IconButton, InlineAlert, ScrollRegion, SegmentedControl, SegmentedItem, StatusBadge,
    StatusBadgeVariant, StatusTone, ToolbarSeparator, action_button, typography,
};
use crate::format;
use crate::layout::{HeightClass, WindowClass};
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::state::{MediaPreviewMode, UiPreferences};

const TOP_BAND_HEIGHT: f32 = 48.;
const FILMSTRIP_HEIGHT: f32 = 72.;
const INFO_WIDTH: f32 = 300.;
const FILMSTRIP_FRAME_HEIGHT: f32 = 56.;
const FILMSTRIP_MIN_WIDTH: f32 = 40.;
const FILMSTRIP_MAX_WIDTH: f32 = 100.;
const NAV_HIT_SIZE: f32 = 40.;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.;
const ZOOM_STEP: f32 = 1.25;
const DRAG_THRESHOLD: f32 = 4.;
const DIALOG_VIEWPORT_FRACTION: f32 = 0.85;
const DIALOG_DEFAULT_ASPECT: f32 = 16. / 9.;
const DIALOG_AUDIO_HEIGHT: f32 = 180.;
const VIEWER_CACHE_BYTES: usize = 192 << 20;
const CHROME_TIMEOUT: Duration = Duration::new(2, 0);
const OPACITY_EPSILON: f32 = 0.001;
const TOP_BAR_CONTROL_SIZE: ControlSize = ControlSize::Medium;

type BoundsResolver = dyn Fn(&Window, &App) -> Option<Bounds<Pixels>>;
type RestoreHook = dyn Fn(&mut Window, &mut App);

#[derive(Clone)]
pub struct ViewerOrigin {
    item: ElementId,
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
    presentation: Option<ThumbnailPresentation>,
    current_bounds: Option<Rc<BoundsResolver>>,
    restore: Option<Rc<RestoreHook>>,
}

impl ViewerOrigin {
    pub fn new(item: ElementId, bounds: Bounds<Pixels>, focus: FocusHandle) -> Self {
        Self {
            item,
            bounds,
            focus,
            presentation: None,
            current_bounds: None,
            restore: None,
        }
    }

    pub fn thumbnail(mut self, presentation: ThumbnailPresentation) -> Self {
        self.presentation = Some(presentation);
        self
    }

    pub fn current_bounds(
        mut self,
        resolver: impl Fn(&Window, &App) -> Option<Bounds<Pixels>> + 'static,
    ) -> Self {
        self.current_bounds = Some(Rc::new(resolver));
        self
    }

    pub fn on_restore_focus(mut self, hook: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.restore = Some(Rc::new(hook));
        self
    }

    fn resolve(&self, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
        match &self.current_bounds {
            Some(resolver) => resolver(window, cx),
            None => Some(self.bounds),
        }
    }

    fn item_id(&self) -> &ElementId {
        &self.item
    }

    fn restore_focus(&self, window: &mut Window, cx: &mut App) {
        match &self.restore {
            Some(hook) => hook(window, cx),
            None => self.focus.focus(window, cx),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerOpenResult {
    Opened,
    Empty,
    OverlayActive,
    HostUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverRegion {
    TopBand,
    Previous,
    Next,
    Filmstrip,
}

impl HoverRegion {
    fn available(self, filmstrip_visible: bool, nav_visible: bool) -> bool {
        match self {
            HoverRegion::TopBand => true,
            HoverRegion::Previous | HoverRegion::Next => nav_visible,
            HoverRegion::Filmstrip => filmstrip_visible,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HoverRegions {
    top_band: bool,
    previous: bool,
    next: bool,
    filmstrip: bool,
}

impl HoverRegions {
    fn set(&mut self, region: HoverRegion, hovered: bool) {
        match region {
            HoverRegion::TopBand => self.top_band = hovered,
            HoverRegion::Previous => self.previous = hovered,
            HoverRegion::Next => self.next = hovered,
            HoverRegion::Filmstrip => self.filmstrip = hovered,
        }
    }

    fn any(self) -> bool {
        self.top_band || self.previous || self.next || self.filmstrip
    }

    fn any_nav(self) -> bool {
        self.previous || self.next
    }

    fn chrome_hovered(self, filmstrip_visible: bool, nav_visible: bool) -> bool {
        self.top_band || (nav_visible && self.any_nav()) || (filmstrip_visible && self.filmstrip)
    }

    fn nav_hovered(self, nav_visible: bool) -> bool {
        nav_visible && self.any_nav()
    }

    fn clear_unavailable(&mut self, filmstrip_visible: bool, nav_visible: bool) -> bool {
        let mut cleared = false;
        if !filmstrip_visible && self.filmstrip {
            self.filmstrip = false;
            cleared = true;
        }
        if !nav_visible {
            cleared |= self.previous || self.next;
            self.previous = false;
            self.next = false;
        }
        cleared
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ViewerPhase {
    OpenPriming,
    Opening,
    Open,
    ClosePriming,
    Closing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Zoom {
    #[default]
    Fit,
    Manual(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ViewerTransform {
    zoom: Zoom,
    center: Point<f32>,
}

impl ViewerTransform {
    fn fit() -> Self {
        Self::default()
    }

    fn zoom_value(&self, native: GeometrySize<f32>, viewport: GeometrySize<f32>) -> Option<f32> {
        match self.zoom {
            Zoom::Fit => fit_zoom(native, viewport),
            Zoom::Manual(value) => {
                if value.is_finite() && value > 0. {
                    Some(value)
                } else {
                    fit_zoom(native, viewport)
                }
            }
        }
    }

    fn displayed(
        &self,
        native: GeometrySize<f32>,
        viewport: GeometrySize<f32>,
    ) -> Option<(GeometrySize<f32>, f32)> {
        let zoom = self.zoom_value(native, viewport)?;
        let size = GeometrySize {
            width: native.width * zoom,
            height: native.height * zoom,
        };
        (size.width.is_finite() && size.height.is_finite() && size.width > 0. && size.height > 0.)
            .then_some((size, zoom))
    }

    fn clamp_center(&mut self, displayed: GeometrySize<f32>) {
        self.center = Point {
            x: self
                .center
                .x
                .clamp(-displayed.width / 2., displayed.width / 2.),
            y: self
                .center
                .y
                .clamp(-displayed.height / 2., displayed.height / 2.),
        };
    }

    fn pan_allowed(&self, native: GeometrySize<f32>, viewport: GeometrySize<f32>) -> bool {
        let (Some(fit), Zoom::Manual(value)) = (fit_zoom(native, viewport), self.zoom) else {
            return false;
        };
        value > fit
    }

    fn zoom_by(
        &mut self,
        factor: f32,
        anchor: Point<f32>,
        native: GeometrySize<f32>,
        viewport: GeometrySize<f32>,
    ) -> bool {
        if !factor.is_finite() || factor <= 0. {
            return false;
        }
        let Some((displayed, current)) = self.displayed(native, viewport) else {
            return false;
        };
        if matches!(self.zoom, Zoom::Fit) && factor <= 1. {
            return false;
        }
        let Some(target) = clamp_manual(current * factor) else {
            return false;
        };
        if target == current {
            return false;
        }
        let ratio = target / current;
        self.zoom = Zoom::Manual(target);
        self.center = anchored_center(self.center, anchor, ratio, displayed);
        if let Some(next) = self.displayed(native, viewport) {
            self.clamp_center(next.0);
        }
        true
    }

    fn zoom_to(
        &mut self,
        target: f32,
        anchor: Point<f32>,
        native: GeometrySize<f32>,
        viewport: GeometrySize<f32>,
    ) -> bool {
        let Some(target) = clamp_manual(target) else {
            return false;
        };
        let Some((displayed, current)) = self.displayed(native, viewport) else {
            return false;
        };
        if (target - current).abs() < f32::EPSILON {
            if self.zoom != Zoom::Manual(target) {
                self.zoom = Zoom::Manual(target);
                return true;
            }
            return false;
        }
        let ratio = target / current;
        self.zoom = Zoom::Manual(target);
        self.center = anchored_center(self.center, anchor, ratio, displayed);
        if let Some(next) = self.displayed(native, viewport) {
            self.clamp_center(next.0);
        }
        true
    }

    fn toggle_native(
        &mut self,
        anchor: Point<f32>,
        native: GeometrySize<f32>,
        viewport: GeometrySize<f32>,
        measurable: bool,
    ) -> bool {
        if !measurable {
            return false;
        }
        if matches!(self.zoom, Zoom::Manual(_)) {
            *self = Self::fit();
            return true;
        }
        self.zoom_to(1., anchor, native, viewport)
    }

    fn pan_by(
        &mut self,
        delta: Point<f32>,
        native: GeometrySize<f32>,
        viewport: GeometrySize<f32>,
    ) -> bool {
        if !self.pan_allowed(native, viewport) {
            return false;
        }
        let Some((displayed, _)) = self.displayed(native, viewport) else {
            return false;
        };
        let before = self.center;
        self.center = Point {
            x: self.center.x + delta.x,
            y: self.center.y + delta.y,
        };
        self.clamp_center(displayed);
        self.center != before
    }
}

fn fit_zoom(native: GeometrySize<f32>, viewport: GeometrySize<f32>) -> Option<f32> {
    if !native.width.is_finite()
        || !native.height.is_finite()
        || native.width <= 0.
        || native.height <= 0.
        || !viewport.width.is_finite()
        || !viewport.height.is_finite()
        || viewport.width <= 0.
        || viewport.height <= 0.
    {
        return None;
    }
    let fit = (viewport.width / native.width)
        .min(viewport.height / native.height)
        .min(1.);
    (fit.is_finite() && fit > 0.).then_some(fit)
}

fn clamp_manual(value: f32) -> Option<f32> {
    if !value.is_finite() || value <= 0. {
        return None;
    }
    Some(value.clamp(MIN_ZOOM, MAX_ZOOM))
}

fn anchored_center(
    center: Point<f32>,
    anchor: Point<f32>,
    ratio: f32,
    displayed: GeometrySize<f32>,
) -> Point<f32> {
    let clamped = Point {
        x: anchor.x.clamp(
            center.x - displayed.width / 2.,
            center.x + displayed.width / 2.,
        ),
        y: anchor.y.clamp(
            center.y - displayed.height / 2.,
            center.y + displayed.height / 2.,
        ),
    };
    Point {
        x: clamped.x + (center.x - clamped.x) * ratio,
        y: clamped.y + (center.y - clamped.y) * ratio,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum WheelAction {
    Ignore,
    Pan(Point<f32>),
    Zoom { factor: f32, anchor: Point<f32> },
}

#[derive(Clone, Copy, Debug)]
struct WheelInput {
    delta: Point<f32>,
    zoom_modifier: bool,
    modified: bool,
    line_height: f32,
    pointer: Point<f32>,
}

fn wheel_action(
    transform: &ViewerTransform,
    input: WheelInput,
    native: GeometrySize<f32>,
    viewport: GeometrySize<f32>,
) -> WheelAction {
    if input.zoom_modifier {
        if !input.line_height.is_finite() || input.line_height <= 0. {
            return WheelAction::Ignore;
        }
        let exponent = (input.delta.y / input.line_height).clamp(-4., 4.);
        return WheelAction::Zoom {
            factor: ZOOM_STEP.powf(exponent),
            anchor: input.pointer,
        };
    }
    if input.modified || !transform.pan_allowed(native, viewport) {
        return WheelAction::Ignore;
    }
    WheelAction::Pan(Point {
        x: -input.delta.x,
        y: -input.delta.y,
    })
}

fn clamp_index(index: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(index.min(len - 1))
}

fn compare_queue_bounds(len: usize, index: usize) -> (bool, bool) {
    let last = len.saturating_sub(2);
    let base = index.min(last);
    (len > 1 && base > 0, len > 1 && base < last)
}

fn compare_navigate_target(len: usize, index: usize, delta: isize) -> Option<usize> {
    if len < 2 || delta == 0 {
        return None;
    }
    let last = len - 2;
    let base = index.min(last);
    if delta < 0 {
        (base > 0).then(|| base - 1)
    } else {
        (base < last).then(|| base + 1)
    }
}

fn compare_queue_steps(items: &[MediaItem], index: usize) -> (bool, bool) {
    let (prev, next) = compare_queue_bounds(items.len(), index);
    let last = items.len().saturating_sub(2);
    let base = index.min(last);
    (
        prev && image_pair_indices(items, base.saturating_sub(1)).is_some(),
        next && image_pair_indices(items, base.saturating_add(1)).is_some(),
    )
}

fn stage_inset(cx: &App) -> Pixels {
    cx.global::<AppTheme>().style.space.panel_padding
}

struct RasterFade {
    session_generation: u64,
    item: Option<ElementId>,
    last: Option<Arc<RenderImage>>,
    previous: Option<Arc<RenderImage>>,
    fade_generation: u64,
    primed: bool,
    _release: Subscription,
}

impl RasterFade {
    fn new(cx: &mut Context<Self>) -> Self {
        let release = cx.on_release(|fade, cx| fade.clear(None, cx));
        Self {
            session_generation: 0,
            item: None,
            last: None,
            previous: None,
            fade_generation: 0,
            primed: false,
            _release: release,
        }
    }

    fn clear(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.item = None;
        self.primed = false;
        if let Some(image) = self.last.take() {
            drop_if_unique(image, window.as_deref_mut(), cx);
        }
        if let Some(image) = self.previous.take() {
            drop_if_unique(image, window, cx);
        }
    }
}

fn raster_fade(
    fade: &Entity<RasterFade>,
    session_generation: u64,
    item: &MediaItem,
    image: Option<&Arc<RenderImage>>,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> (Option<Arc<RenderImage>>, f32) {
    if !enabled || cx.reduce_motion() {
        return (None, 1.);
    }
    let Some(image) = image else {
        return (None, 1.);
    };
    let (reset, unchanged, previous_stored, last_stored, generation, primed) = {
        let state = fade.read(cx);
        (
            state.session_generation != session_generation
                || state.item.as_ref() != Some(item.id()),
            state
                .last
                .as_ref()
                .is_some_and(|last| Arc::ptr_eq(last, image)),
            state.previous.clone(),
            state.last.clone(),
            state.fade_generation,
            state.primed,
        )
    };
    if reset {
        let fade_entity = fade.clone();
        let item_id = item.id().clone();
        let next_image = image.clone();
        window.defer(cx, move |window, cx| {
            fade_entity.update(cx, |state, cx| {
                if let Some(old) = state.last.take() {
                    drop_if_unique(old, Some(window), cx);
                }
                if let Some(old) = state.previous.take() {
                    drop_if_unique(old, Some(window), cx);
                }
                state.session_generation = session_generation;
                state.item = Some(item_id);
                state.last = Some(next_image);
                state.fade_generation = state.fade_generation.wrapping_add(1);
                state.primed = false;
            });
        });
        return (None, 1.);
    }
    let (previous, active_generation, is_primed) = if !unchanged {
        let next_generation = generation.wrapping_add(1);
        let fade_entity = fade.clone();
        let next_image = image.clone();
        window.defer(cx, move |window, cx| {
            fade_entity.update(cx, |state, cx| {
                if state
                    .last
                    .as_ref()
                    .is_some_and(|last| Arc::ptr_eq(last, &next_image))
                {
                    return;
                }
                if let Some(old) = state.previous.take() {
                    drop_if_unique(old, Some(window), cx);
                }
                state.previous = state.last.take();
                state.last = Some(next_image);
                state.fade_generation = state.fade_generation.wrapping_add(1);
                state.primed = false;
            });
        });
        (last_stored, next_generation, false)
    } else {
        (previous_stored, generation, primed)
    };
    let Some(previous) = previous else {
        return (None, 1.);
    };
    let transition = ElementId::NamedInteger(
        "media-viewer-raster-fade-transition".into(),
        active_generation,
    );
    if !is_primed {
        motion::transition(
            transition.clone(),
            0.,
            MotionDuration::Instant,
            MotionEasing::Enter,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let fade_entity = fade.clone();
        window.defer(cx, move |_, cx| {
            fade_entity.update(cx, |state, _| {
                if state.fade_generation == active_generation {
                    state.primed = true;
                }
            });
        });
    }
    let progress = motion::transition(
        transition,
        1.,
        MotionDuration::Fast,
        MotionEasing::Enter,
        MotionChannel::Opacity,
        window,
        cx,
    );
    if progress >= 1. {
        let fade_entity = fade.clone();
        window.defer(cx, move |window, cx| {
            let finished = fade_entity.update(cx, |state, _| {
                if state.fade_generation == active_generation {
                    state.previous.take()
                } else {
                    None
                }
            });
            if let Some(old) = finished {
                drop_if_unique(old, Some(window), cx);
            }
        });
        return (None, 1.);
    }
    (Some(previous), progress)
}

fn target_index(len: usize, index: usize, delta: isize) -> Option<usize> {
    if len <= 1 {
        return None;
    }
    let next = index as isize + delta;
    if next < 0 || next >= len as isize {
        return None;
    }
    Some(next as usize)
}

fn compare_pair_indices(len: usize, index: usize) -> Option<(usize, usize)> {
    if len < 2 {
        return None;
    }
    if index + 1 < len {
        Some((index, index + 1))
    } else if index > 0 {
        Some((index, index - 1))
    } else {
        None
    }
}

fn image_pair_indices(items: &[MediaItem], index: usize) -> Option<(usize, usize)> {
    let (before, after) = compare_pair_indices(items.len(), index)?;
    let before_item = items.get(before)?;
    let after_item = items.get(after)?;
    if before_item.asset_type() != AssetType::Image || after_item.asset_type() != AssetType::Image {
        return None;
    }
    Some((before, after))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InterestPlan {
    visible: Vec<usize>,
    prefetch: Vec<usize>,
}

fn single_interest(len: usize, index: usize, strip: Option<Range<usize>>) -> InterestPlan {
    if len == 0 || index >= len {
        return InterestPlan::default();
    }
    let mut visible = vec![index];
    if index > 0 {
        visible.push(index - 1);
    }
    if index + 1 < len {
        visible.push(index + 1);
    }
    let mut prefetch = Vec::new();
    if let Some(strip) = strip {
        for candidate in strip {
            if candidate < len && !visible.contains(&candidate) {
                prefetch.push(candidate);
            }
        }
    }
    InterestPlan { visible, prefetch }
}

fn compare_interest(before: usize, after: usize) -> InterestPlan {
    let mut visible = vec![before];
    if after != before {
        visible.push(after);
    }
    InterestPlan {
        visible,
        prefetch: Vec::new(),
    }
}

fn strip_range(widths: &[f32], viewport: f32, offset: f32) -> Range<usize> {
    if widths.is_empty() || !viewport.is_finite() || viewport <= 0. || !offset.is_finite() {
        return 0..0;
    }
    let start = (offset - viewport).max(0.);
    let end = offset + viewport * 2.;
    let mut first = widths.len();
    let mut last = 0;
    let mut cursor = 0.;
    for (index, width) in widths.iter().enumerate() {
        if width.is_finite() && *width > 0. {
            if cursor + width > start && index < first {
                first = index;
            }
            if cursor < end {
                last = index + 1;
            }
            cursor += width;
        }
    }
    if first >= widths.len() {
        return 0..0;
    }
    first..last.max(first)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ReverseCheck {
    item_unchanged: bool,
    origin_visible: bool,
    raster_available: bool,
    single_mode: bool,
    raster_intersects: bool,
}

fn reversed_transition_allowed(check: ReverseCheck) -> bool {
    check.item_unchanged
        && check.origin_visible
        && check.raster_available
        && check.single_mode
        && check.raster_intersects
}

pub(crate) fn visible_origin(bounds: Bounds<Pixels>, viewport: Bounds<Pixels>) -> bool {
    bounds.size.width > px(0.)
        && bounds.size.height > px(0.)
        && viewport.intersect(&bounds) == bounds
}

fn chrome_should_hide(
    active: bool,
    open: bool,
    visible: bool,
    dragging: bool,
    hovered: bool,
    control_focused: bool,
) -> bool {
    active && open && visible && !dragging && !hovered && !control_focused
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NativeExtent {
    size: GeometrySize<f32>,
    measurable: bool,
}

fn viewer_native(
    item: &MediaItem,
    presentation: Option<&ThumbnailPresentation>,
    scale: f32,
) -> Option<NativeExtent> {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    let dimensions = presentation
        .and_then(|presentation| presentation.image_metadata())
        .map(ImageMetadata::dimensions)
        .or_else(|| {
            item.metadata_ref()
                .image
                .as_ref()
                .map(ImageMetadata::dimensions)
        })
        .or_else(|| item.metadata_ref().dimensions);
    let (width, height) = dimensions?;
    if width == 0 || height == 0 {
        return Some(NativeExtent {
            size: GeometrySize {
                width: 1000.,
                height: 1000.,
            },
            measurable: false,
        });
    }
    Some(NativeExtent {
        size: GeometrySize {
            width: width as f32 / scale,
            height: height as f32 / scale,
        },
        measurable: true,
    })
}

fn aspect_of(native: Option<NativeExtent>, presentation: Option<&ThumbnailPresentation>) -> f32 {
    if let Some(native) = native
        && native.size.height > 0.
    {
        return native.size.width / native.size.height;
    }
    presentation
        .and_then(|presentation| presentation.image_metadata())
        .map(|metadata| {
            let (width, height) = metadata.dimensions();
            width as f32 / height.max(1) as f32
        })
        .filter(|aspect| aspect.is_finite() && *aspect > 0.)
        .unwrap_or(1.)
}

fn frame_bounds(
    native: Option<NativeExtent>,
    center: Bounds<Pixels>,
    transform: ViewerTransform,
) -> Bounds<Pixels> {
    let viewport = GeometrySize {
        width: center.size.width.as_f32(),
        height: center.size.height.as_f32(),
    };
    let Some(native) = native else {
        return center;
    };
    let Some((displayed, _)) = transform.displayed(native.size, viewport) else {
        return center;
    };
    let origin = Point {
        x: center.origin.x.as_f32() + viewport.width / 2. - displayed.width / 2.
            + transform.center.x,
        y: center.origin.y.as_f32() + viewport.height / 2. - displayed.height / 2.
            + transform.center.y,
    };
    Bounds::new(
        Point {
            x: px(origin.x),
            y: px(origin.y),
        },
        GeometrySize {
            width: px(displayed.width),
            height: px(displayed.height),
        },
    )
}

fn lerp_bounds(from: Bounds<Pixels>, to: Bounds<Pixels>, progress: f32) -> Bounds<Pixels> {
    let progress = progress.clamp(0., 1.);
    let lerp = |start: f32, end: f32| start + (end - start) * progress;
    Bounds::new(
        Point {
            x: px(lerp(from.origin.x.as_f32(), to.origin.x.as_f32())),
            y: px(lerp(from.origin.y.as_f32(), to.origin.y.as_f32())),
        },
        GeometrySize {
            width: px(lerp(from.size.width.as_f32(), to.size.width.as_f32())),
            height: px(lerp(from.size.height.as_f32(), to.size.height.as_f32())),
        },
    )
}

fn merge_info_item(item: &MediaItem, presentation: Option<&ThumbnailPresentation>) -> MediaItem {
    if item.metadata_ref().image.is_some() {
        return item.clone();
    }
    let Some(metadata) = presentation.and_then(|presentation| presentation.image_metadata()) else {
        return item.clone();
    };
    item.clone()
        .metadata(item.metadata_ref().clone().image(metadata.clone()))
}

fn backdrop_label(backdrop: MediaBackdrop) -> SharedString {
    match backdrop {
        MediaBackdrop::Dark => t!("media.viewer.dark").into_owned().into(),
        MediaBackdrop::Light => t!("media.viewer.light").into_owned().into(),
        MediaBackdrop::Gray => t!("media.viewer.gray").into_owned().into(),
        MediaBackdrop::Checker => t!("media.viewer.checker").into_owned().into(),
    }
}

fn next_backdrop(backdrop: MediaBackdrop) -> MediaBackdrop {
    match backdrop {
        MediaBackdrop::Dark => MediaBackdrop::Light,
        MediaBackdrop::Light => MediaBackdrop::Gray,
        MediaBackdrop::Gray => MediaBackdrop::Checker,
        MediaBackdrop::Checker => MediaBackdrop::Dark,
    }
}

#[derive(Clone, Copy, Debug)]
struct ViewerLayout {
    panel: Bounds<Pixels>,
    stage: Bounds<Pixels>,
    center: Bounds<Pixels>,
    filmstrip: Option<Bounds<Pixels>>,
    info: Option<Bounds<Pixels>>,
}

fn layout_for(
    viewport: GeometrySize<Pixels>,
    info_open: bool,
    filmstrip: bool,
    inset: Pixels,
) -> ViewerLayout {
    let top = px(TOP_BAND_HEIGHT);
    let info_width = if info_open { px(INFO_WIDTH) } else { px(0.) };
    let strip_height = if filmstrip {
        px(FILMSTRIP_HEIGHT)
    } else {
        px(0.)
    };
    let stage = Bounds::new(
        Point { x: px(0.), y: top },
        GeometrySize {
            width: (viewport.width - info_width).max(px(0.)),
            height: (viewport.height - top - strip_height).max(px(0.)),
        },
    );
    let center = Bounds::new(
        Point {
            x: stage.origin.x + inset,
            y: stage.origin.y + inset,
        },
        GeometrySize {
            width: (stage.size.width - inset * 2.).max(px(0.)),
            height: (stage.size.height - inset * 2.).max(px(0.)),
        },
    );
    let filmstrip = filmstrip.then(|| {
        Bounds::new(
            Point {
                x: px(0.),
                y: (viewport.height - px(FILMSTRIP_HEIGHT)).max(top),
            },
            GeometrySize {
                width: (viewport.width - info_width).max(px(0.)),
                height: px(FILMSTRIP_HEIGHT),
            },
        )
    });
    let info = info_open.then(|| {
        Bounds::new(
            Point {
                x: (viewport.width - info_width).max(px(0.)),
                y: top,
            },
            GeometrySize {
                width: info_width,
                height: (viewport.height - top).max(px(0.)),
            },
        )
    });
    ViewerLayout {
        panel: Bounds::new(Point::default(), viewport),
        stage,
        center,
        filmstrip,
        info,
    }
}

fn contain(aspect: f32, limit: GeometrySize<f32>) -> GeometrySize<f32> {
    let width = limit.width.min(limit.height * aspect);
    GeometrySize {
        width,
        height: width / aspect,
    }
}

fn dialog_layout_for(
    viewport: GeometrySize<Pixels>,
    asset_type: AssetType,
    native: Option<NativeExtent>,
    theme: &AppTheme,
) -> ViewerLayout {
    let inset = theme.style.space.panel_padding.as_f32();
    let margin = theme.style.layout.overlay_edge_margin.as_f32() * 2.;
    let panel_limit = GeometrySize {
        width: (viewport.width.as_f32() * DIALOG_VIEWPORT_FRACTION)
            .min(viewport.width.as_f32() - margin)
            .max(0.),
        height: (viewport.height.as_f32() * DIALOG_VIEWPORT_FRACTION)
            .min(viewport.height.as_f32() - margin)
            .max(0.),
    };
    let chrome = GeometrySize {
        width: inset * 2.,
        height: TOP_BAND_HEIGHT + inset * 2.,
    };
    let limit = GeometrySize {
        width: (panel_limit.width - chrome.width).max(1.),
        height: (panel_limit.height - chrome.height).max(1.),
    };
    let native = native
        .filter(|native| native.measurable && native.size.width > 0. && native.size.height > 0.)
        .map(|native| native.size);
    let content = match (asset_type, native) {
        (AssetType::Audio, _) => GeometrySize {
            width: theme.style.layout.dialog_lg.as_f32(),
            height: DIALOG_AUDIO_HEIGHT,
        },
        (AssetType::Image, Some(native)) => {
            let zoom = fit_zoom(native, limit).unwrap_or(1.);
            GeometrySize {
                width: native.width * zoom,
                height: native.height * zoom,
            }
        }
        (_, native) => contain(
            native.map_or(DIALOG_DEFAULT_ASPECT, |native| native.width / native.height),
            limit,
        ),
    };
    let minimum_height = match asset_type {
        AssetType::Audio => 0.,
        _ => theme.style.layout.dialog_sm.as_f32(),
    };
    let size = GeometrySize {
        width: px((content.width + chrome.width)
            .max(theme.style.layout.dialog_md.as_f32())
            .min(panel_limit.width)),
        height: px((content.height + chrome.height)
            .max(minimum_height)
            .min(panel_limit.height)),
    };
    let panel = Bounds::new(
        Point {
            x: (viewport.width - size.width) / 2.,
            y: (viewport.height - size.height) / 2.,
        },
        size,
    );
    let top = px(TOP_BAND_HEIGHT);
    let stage = Bounds::new(
        Point {
            x: panel.origin.x,
            y: panel.origin.y + top,
        },
        GeometrySize {
            width: size.width,
            height: (size.height - top).max(px(0.)),
        },
    );
    let inset = px(inset);
    let center = Bounds::new(
        Point {
            x: stage.origin.x + inset,
            y: stage.origin.y + inset,
        },
        GeometrySize {
            width: (stage.size.width - inset * 2.).max(px(0.)),
            height: (stage.size.height - inset * 2.).max(px(0.)),
        },
    );
    ViewerLayout {
        panel,
        stage,
        center,
        filmstrip: None,
        info: None,
    }
}

fn filmstrip_allowed_for(viewport: GeometrySize<Pixels>, comparing: bool) -> bool {
    !comparing
        && matches!(
            WindowClass::from_width(viewport.width),
            WindowClass::Wide | WindowClass::Ultra
        )
        && matches!(
            HeightClass::from_height(viewport.height),
            HeightClass::Regular
        )
}

fn filmstrip_tile_width(item: &MediaItem) -> f32 {
    let aspect = item
        .metadata_ref()
        .image
        .as_ref()
        .map(|metadata| {
            let (width, height) = metadata.dimensions();
            width as f32 / height.max(1) as f32
        })
        .or_else(|| {
            item.metadata_ref()
                .dimensions
                .map(|(width, height)| width as f32 / height.max(1) as f32)
        })
        .filter(|aspect| aspect.is_finite() && *aspect > 0.)
        .unwrap_or(1.);
    (FILMSTRIP_FRAME_HEIGHT * aspect).clamp(FILMSTRIP_MIN_WIDTH, FILMSTRIP_MAX_WIDTH)
}

fn strip_widths(items: &[MediaItem], gap: Pixels) -> Vec<GeometrySize<Pixels>> {
    items
        .iter()
        .map(|item| GeometrySize {
            width: px(filmstrip_tile_width(item)) + gap,
            height: px(FILMSTRIP_FRAME_HEIGHT),
        })
        .collect()
}

fn request_for(
    item: &MediaItem,
    frame: GeometrySize<Pixels>,
    scale: f32,
    tier: DecodeTier,
) -> ThumbnailRequest {
    ThumbnailRequest::new(item.clone(), frame, scale, MediaFit::Contain, tier)
}

#[derive(Clone, Debug)]
struct ComparePair {
    before: MediaItem,
    after: MediaItem,
}

struct SessionRequest {
    app: Option<AppHandle>,
    items: Vec<MediaItem>,
    index: usize,
    origin: Option<ViewerOrigin>,
    compare: Option<ComparePair>,
    mode: MediaPreviewMode,
}

struct CenterGeometry {
    layout: ViewerLayout,
    item: MediaItem,
    native: Option<NativeExtent>,
}

#[derive(Clone, Copy, Debug)]
struct DragState {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moved: bool,
    pannable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewerPlaybackKind {
    Video,
    Audio,
}

enum ViewerPlayerEntity {
    Video(Entity<VideoPlayer>),
    Audio(Entity<AudioPlayer>),
}

struct ViewerPlayer {
    item: ElementId,
    revision: u64,
    entity: ViewerPlayerEntity,
}

struct ViewerSession {
    items: Vec<MediaItem>,
    index: usize,
    generation: u64,
    mode: MediaPreviewMode,
    returns_to_dialog: bool,
    phase: ViewerPhase,
    origin: Option<ViewerOrigin>,
    restore_focus: Option<WeakFocusHandle>,
    transform: ViewerTransform,
    info_open: bool,
    info_expanded: bool,
    compare: Option<ComparePair>,
    compare_mode: CompareMode,
    compare_from_viewer: bool,
    sprite: Option<Arc<RenderImage>>,
    origin_rect: Option<Bounds<Pixels>>,
    close_from: Option<Bounds<Pixels>>,
    close_to: Option<Bounds<Pixels>>,
    reverse_close: bool,
    chrome_visible: bool,
    window_viewport: GeometrySize<Pixels>,
    strip_offset: Pixels,
    strip_viewport: Option<Pixels>,
    filmstrip_centered: Option<usize>,
    reveal_error: Option<SharedString>,
    drag: Option<DragState>,
}

pub struct MediaViewer {
    app: Option<AppHandle>,
    focus: FocusHandle,
    cache: Option<Entity<ThumbnailCache>>,
    _cache_observation: Option<Subscription>,
    _activation: Option<Subscription>,
    raster_fade: Entity<RasterFade>,
    compare_state: Option<Entity<CompareState>>,
    session: Option<ViewerSession>,
    player: Option<ViewerPlayer>,
    player_request: u64,
    backdrop: Option<MediaBackdrop>,
    backdrop_chosen: bool,
    info_preference: bool,
    hover: HoverRegions,
    chrome_task: Option<Task<()>>,
    interest_task: Option<Task<()>>,
    filmstrip_scroll: VirtualListScrollHandle,
    generation: u64,
}

impl MediaViewer {
    pub fn register(cx: &mut App) {
        Root::register_plugin::<MediaViewer>(cx, Self::new);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if let Some(session) = this.session.as_mut() {
                session.drag = None;
            }
            if let Some(state) = this.compare_state.clone() {
                state.update(cx, |state, cx| state.end_drag(cx));
            }
            if window.is_window_active() {
                this.arm_chrome_timer(window, cx);
            } else {
                this.cancel_chrome_timer();
            }
        });
        let raster_fade = cx.new(RasterFade::new);
        Self {
            app: None,
            focus: cx.focus_handle(),
            cache: None,
            _cache_observation: None,
            _activation: Some(activation),
            raster_fade,
            compare_state: None,
            session: None,
            player: None,
            player_request: 0,
            backdrop: None,
            backdrop_chosen: false,
            info_preference: false,
            hover: HoverRegions::default(),
            chrome_task: None,
            interest_task: None,
            filmstrip_scroll: VirtualListScrollHandle::new(),
            generation: 0,
        }
    }

    pub fn open(
        app: AppHandle,
        items: Vec<MediaItem>,
        index: usize,
        origin: Option<ViewerOrigin>,
        window: &mut Window,
        cx: &mut App,
    ) -> ViewerOpenResult {
        if items.is_empty() {
            return ViewerOpenResult::Empty;
        }
        let Some(root) = window.root::<Root>().flatten() else {
            return ViewerOpenResult::HostUnavailable;
        };
        let Some(viewer) = root.read(cx).plugin::<MediaViewer>() else {
            return ViewerOpenResult::HostUnavailable;
        };
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return ViewerOpenResult::OverlayActive;
        }
        let mode = UiPreferences::global(cx)
            .map(|preferences| preferences.read(cx).media_preview_mode())
            .unwrap_or_default();
        viewer.update(cx, |viewer, cx| {
            if viewer.session.is_some() {
                return ViewerOpenResult::OverlayActive;
            }
            viewer.start_session(
                SessionRequest {
                    app: Some(app),
                    items,
                    index,
                    origin,
                    compare: None,
                    mode,
                },
                window,
                cx,
            );
            ViewerOpenResult::Opened
        })
    }

    pub fn open_compare(
        app: AppHandle,
        before: MediaItem,
        after: MediaItem,
        origin: Option<ViewerOrigin>,
        window: &mut Window,
        cx: &mut App,
    ) -> ViewerOpenResult {
        if before.id() == after.id() {
            return ViewerOpenResult::Empty;
        }
        if before.asset_type() != AssetType::Image || after.asset_type() != AssetType::Image {
            return ViewerOpenResult::Empty;
        }
        let Some(root) = window.root::<Root>().flatten() else {
            return ViewerOpenResult::HostUnavailable;
        };
        let Some(viewer) = root.read(cx).plugin::<MediaViewer>() else {
            return ViewerOpenResult::HostUnavailable;
        };
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return ViewerOpenResult::OverlayActive;
        }
        let pair = ComparePair {
            before: before.clone(),
            after: after.clone(),
        };
        viewer.update(cx, |viewer, cx| {
            if viewer.session.is_some() {
                return ViewerOpenResult::OverlayActive;
            }
            viewer.start_session(
                SessionRequest {
                    app: Some(app),
                    items: vec![before, after],
                    index: 0,
                    origin,
                    compare: Some(pair),
                    mode: MediaPreviewMode::Fullscreen,
                },
                window,
                cx,
            );
            ViewerOpenResult::Opened
        })
    }

    fn installed(window: &mut Window, cx: &mut App) -> Option<Entity<Self>> {
        let root = window.root::<Root>().flatten()?;
        root.read(cx).plugin::<MediaViewer>()
    }

    pub fn close(window: &mut Window, cx: &mut App) {
        if let Some(viewer) = Self::installed(window, cx) {
            viewer.update(cx, |viewer, cx| viewer.request_close(window, cx));
        }
    }

    pub(crate) fn dismiss(window: &mut Window, cx: &mut App) {
        let Some(viewer) = Self::installed(window, cx) else {
            return;
        };
        viewer.update(cx, |viewer, cx| {
            viewer.release_player(cx);
            if let Some(session) = viewer.session.as_mut() {
                session.origin = None;
                session.restore_focus = None;
            }
            viewer.finish_close(window, cx);
        });
    }

    pub(crate) fn modal_active(window: &mut Window, cx: &mut App) -> bool {
        window.has_active_dialog(cx)
            || Self::installed(window, cx).is_some_and(|viewer| viewer.read(cx).is_open())
    }

    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    fn start_session(
        &mut self,
        request: SessionRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SessionRequest {
            app,
            items,
            index,
            origin,
            compare,
            mode,
        } = request;
        let Some(index) = clamp_index(index, items.len()) else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        if let Some(app) = app {
            self.app = Some(app.clone());
            if self.cache.is_none() {
                let cache = cx.new(|cx| ThumbnailCache::new(app, VIEWER_CACHE_BYTES, cx));
                let observation = cx.observe_in(&cache, window, |this, _, window, cx| {
                    let Some(session) = this.session.as_ref() else {
                        return;
                    };
                    let closing = matches!(
                        session.phase,
                        ViewerPhase::ClosePriming | ViewerPhase::Closing
                    );
                    if !closing && this.interest_task.is_none() {
                        this.update_interest(window, cx);
                    }
                    cx.notify();
                });
                self.cache = Some(cache);
                self._cache_observation = Some(observation);
            }
        }
        if !self.backdrop_chosen {
            self.backdrop = Some(match cx.global::<AppTheme>().mode {
                ResolvedMode::Light => MediaBackdrop::Light,
                ResolvedMode::Dark => MediaBackdrop::Dark,
            });
        }
        if self.compare_state.is_none() {
            self.compare_state = Some(cx.new(CompareState::new));
        }
        let restore_focus = window.focused(cx).map(|focus| focus.downgrade());
        let item = items.get(index).cloned();
        let sprite = item.as_ref().and_then(|item| {
            origin
                .as_ref()
                .filter(|origin| origin.item_id() == item.id())
                .and_then(|origin| origin.presentation.as_ref())
                .and_then(|presentation| presentation.image().cloned())
                .or_else(|| {
                    self.cache
                        .as_ref()
                        .and_then(|cache| cache.read(cx).best_contained(item))
                        .and_then(|presentation| presentation.image().cloned())
                })
        });
        let origin_rect = origin.as_ref().and_then(|origin| {
            let has_source_image = origin
                .presentation
                .as_ref()
                .is_some_and(|presentation| presentation.image().is_some());
            (compare.is_none()
                && mode == MediaPreviewMode::Fullscreen
                && has_source_image
                && item
                    .as_ref()
                    .is_some_and(|item| origin.item_id() == item.id())
                && visible_origin(origin.bounds, window.fully_visible_bounds()))
            .then_some(origin.bounds)
        });
        if let Some(state) = self.compare_state.clone() {
            state.update(cx, |state, cx| {
                state.reset(cx);
                state.clear_viewports(cx);
            });
        }
        self.session = Some(ViewerSession {
            items,
            index,
            generation,
            mode,
            returns_to_dialog: mode == MediaPreviewMode::Dialog,
            phase: ViewerPhase::OpenPriming,
            origin,
            restore_focus,
            transform: ViewerTransform::fit(),
            info_open: self.info_preference,
            info_expanded: false,
            compare,
            compare_mode: CompareMode::SideBySide,
            compare_from_viewer: false,
            sprite,
            origin_rect,
            close_from: None,
            close_to: None,
            reverse_close: false,
            chrome_visible: false,
            window_viewport: window.viewport_size(),
            strip_offset: px(0.),
            strip_viewport: None,
            filmstrip_centered: None,
            reveal_error: None,
            drag: None,
        });
        self.hover = HoverRegions::default();
        self.update_interest(window, cx);
        self.sync_player(window, cx);
        cx.notify();
    }

    fn sync_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            self.release_player(cx);
            return;
        };
        let generation = session.generation;
        let index = session.index;
        let items = session.items.clone();
        let Some(item) = items.get(index).cloned() else {
            self.release_player(cx);
            return;
        };
        let kind = match item.asset_type() {
            AssetType::Video => ViewerPlaybackKind::Video,
            AssetType::Audio => ViewerPlaybackKind::Audio,
            _ => {
                self.release_player(cx);
                return;
            }
        };
        if self.player.as_ref().is_some_and(|player| {
            player.item == *item.id() && player.revision == item.revision_tag()
        }) {
            return;
        }
        self.release_player(cx);
        let app = self.app.clone();
        let request = self.player_request;
        let id = item.id().clone();
        let revision = item.revision_tag();
        let label = item.label().clone();
        let source = item.source().clone();
        let backdrop = self.backdrop;
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = resolve_source_path(app.as_ref(), &source).await else {
                return;
            };
            let result = cx.update(|window, cx| {
                this.update(cx, |viewer, cx| {
                    viewer.install_player(
                        request, generation, index, items, id, revision, label, path, kind,
                        backdrop, window, cx,
                    );
                })
            });
            if let Err(error) = result {
                logging::debug!(reason = %error, "media viewer player install dropped");
            }
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Player install receives the resolved item identity and presentation inputs."
    )]
    fn install_player(
        &mut self,
        request: u64,
        generation: u64,
        index: usize,
        items: Vec<MediaItem>,
        id: ElementId,
        revision: u64,
        label: SharedString,
        path: std::path::PathBuf,
        kind: ViewerPlaybackKind,
        backdrop: Option<MediaBackdrop>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if request != self.player_request {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if session.generation != generation || session.index != index {
            return;
        }
        let Some(current) = session.items.get(index) else {
            return;
        };
        if current.id() != &id || current.revision_tag() != revision {
            return;
        }
        let app = self.app.clone();
        let viewer = cx.entity().downgrade();
        let source = PlaybackSource::new(path.clone())
            .label(label)
            .origin(PlaybackOrigin::Viewer);
        let element_id = ElementId::NamedChild(Arc::new(id.clone()), "player".into());
        let external_app = app.clone();
        let external_path = path.clone();
        let open_external = move |_: &mut Window, cx: &mut App| {
            let Some(app) = external_app.clone() else {
                return;
            };
            let path = external_path.clone();
            cx.spawn(async move |_| {
                if let Err(error) = app.open_media_path(path).await {
                    logging::warn!(error.code = %error.code(), "media open external failed");
                }
            })
            .detach();
        };
        let reveal_viewer = viewer.clone();
        let reveal = move |_: &mut Window, cx: &mut App| {
            let Some(viewer) = reveal_viewer.upgrade() else {
                return;
            };
            viewer.update(cx, |viewer, cx| viewer.reveal_current(cx));
        };
        let entity = match kind {
            ViewerPlaybackKind::Video => {
                let player = cx.new(|cx| {
                    let player = VideoPlayer::new(element_id, source, window, cx)
                        .on_open_external(open_external)
                        .on_reveal(reveal);
                    match backdrop {
                        Some(backdrop) => player.backdrop(backdrop),
                        None => player,
                    }
                });
                ViewerPlayerEntity::Video(player)
            }
            ViewerPlaybackKind::Audio => {
                let return_app = app.clone();
                let return_items = items.clone();
                let return_index = index;
                let return_handler = move |window: &mut Window, cx: &mut App| {
                    let Some(app) = return_app.clone() else {
                        return;
                    };
                    MediaViewer::open(app, return_items.clone(), return_index, None, window, cx);
                };
                let player = cx.new(|cx| {
                    AudioPlayer::new(element_id, source, window, cx)
                        .on_return(return_handler)
                        .on_open_external(open_external)
                        .on_reveal(reveal)
                });
                ViewerPlayerEntity::Audio(player)
            }
        };
        self.player = Some(ViewerPlayer {
            item: id,
            revision,
            entity,
        });
        cx.notify();
    }

    fn release_player(&mut self, cx: &mut Context<Self>) {
        self.player_request = self.player_request.wrapping_add(1);
        let Some(player) = self.player.take() else {
            return;
        };
        match player.entity {
            ViewerPlayerEntity::Video(player) => {
                player.update(cx, |player, cx| player.close(cx));
            }
            ViewerPlayerEntity::Audio(player) => {
                player.update(cx, |player, cx| player.close(cx));
            }
        }
        cx.notify();
    }

    fn player_element(&self) -> Option<AnyElement> {
        match &self.player.as_ref()?.entity {
            ViewerPlayerEntity::Video(player) => Some(player.clone().into_any_element()),
            ViewerPlayerEntity::Audio(player) => Some(player.clone().into_any_element()),
        }
    }

    fn pair_indices(&self) -> Option<(usize, usize)> {
        let session = self.session.as_ref()?;
        image_pair_indices(&session.items, session.index)
    }

    fn enter_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((before, after)) = self.pair_indices() else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.compare.is_some() {
            return;
        }
        let (Some(before_item), Some(after_item)) = (
            session.items.get(before).cloned(),
            session.items.get(after).cloned(),
        ) else {
            return;
        };
        session.compare = Some(ComparePair {
            before: before_item,
            after: after_item,
        });
        session.compare_mode = CompareMode::SideBySide;
        session.compare_from_viewer = true;
        if let Some(state) = self.compare_state.clone() {
            state.update(cx, |state, cx| {
                state.reset(cx);
                state.clear_viewports(cx);
            });
        }
        self.reconcile_hover_regions(window, cx);
        self.update_interest(window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn exit_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.compare.is_none() {
            return;
        }
        session.compare = None;
        if let Some(state) = self.compare_state.clone() {
            state.update(cx, |state, cx| state.end_drag(cx));
        }
        self.update_interest(window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn set_compare_mode(
        &mut self,
        mode: CompareMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.compare_mode == mode {
            return;
        }
        session.compare_mode = mode;
        if let Some(state) = self.compare_state.clone() {
            state.update(cx, |state, cx| state.clear_viewports(cx));
        }
        cx.notify();
    }

    fn navigate(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let next = if session.compare.is_some() {
            let len = session.items.len();
            let index = session.index;
            let Some(next) = compare_navigate_target(len, index, delta) else {
                return;
            };
            if image_pair_indices(&session.items, next).is_none() {
                return;
            }
            next
        } else {
            let Some(next) = target_index(session.items.len(), session.index, delta) else {
                return;
            };
            next
        };
        if next == session.index {
            return;
        }
        self.navigate_to_index(next, window, cx);
    }

    fn navigate_to_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let changed = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            if index >= session.items.len() {
                return;
            }
            session.index = index;
            session.transform = ViewerTransform::fit();
            session.info_expanded = false;
            session.filmstrip_centered = None;
            session.drag = None;
            session.reveal_error = None;
            if session.compare.is_some()
                && let Some((before, after)) = compare_pair_indices(session.items.len(), index)
                && let (Some(before_item), Some(after_item)) = (
                    session.items.get(before).cloned(),
                    session.items.get(after).cloned(),
                )
            {
                session.compare = Some(ComparePair {
                    before: before_item,
                    after: after_item,
                });
            }
            true
        };
        if changed {
            if self
                .session
                .as_ref()
                .is_some_and(|session| session.compare.is_some())
                && let Some(state) = self.compare_state.clone()
            {
                state.update(cx, |state, cx| {
                    state.reset_view(cx);
                });
            }
            self.release_player(cx);
            self.sync_player(window, cx);
            self.update_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
    }

    fn toggle_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.info_open = !session.info_open;
        self.info_preference = session.info_open;
        self.update_interest(window, cx);
        cx.notify();
    }

    fn toggle_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let compare_open = self
            .session
            .as_ref()
            .is_some_and(|session| session.compare.is_some());
        if compare_open {
            self.exit_compare(window, cx);
        } else {
            self.enter_compare(window, cx);
        }
    }

    fn cycle_backdrop(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(backdrop) = self.backdrop else {
            return;
        };
        let backdrop = next_backdrop(backdrop);
        self.backdrop = Some(backdrop);
        if let Some(ViewerPlayerEntity::Video(video)) =
            self.player.as_ref().map(|player| &player.entity)
        {
            video.update(cx, |video, cx| video.set_backdrop(backdrop, cx));
        }
        self.backdrop_chosen = true;
        cx.notify();
    }

    fn in_dialog(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.mode == MediaPreviewMode::Dialog)
    }

    fn set_preview_mode(
        &mut self,
        mode: MediaPreviewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.mode == mode || session.phase != ViewerPhase::Open || session.compare.is_some() {
            return;
        }
        session.mode = mode;
        session.returns_to_dialog = true;
        session.transform = ViewerTransform::fit();
        session.filmstrip_centered = None;
        session.drag = None;
        session.chrome_visible = true;
        self.reconcile_hover_regions(window, cx);
        self.update_interest(window, cx);
        self.focus.focus(window, cx);
        self.arm_chrome_timer(window, cx);
        cx.notify();
    }

    fn adjust_zoom(&mut self, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_dialog() {
            return;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.compare.is_some())
        {
            let Some(native) = self.compare_native(window, cx) else {
                return;
            };
            let changed = self.compare_state.as_ref().is_some_and(|state| {
                state.update(cx, |state, cx| {
                    state.zoom_by_center(factor, true, native, cx)
                })
            });
            if changed {
                self.arm_chrome_timer(window, cx);
                cx.notify();
            }
            return;
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let scale = window.scale_factor();
        let layout = self.fullscreen_layout(session, cx);
        let Some(item) = session.items.get(session.index) else {
            return;
        };
        let presentation = self.current_presentation(session, scale, cx);
        let Some(native) = viewer_native(item, presentation.as_ref(), scale) else {
            return;
        };
        if !native.measurable || item.asset_type() != AssetType::Image {
            return;
        }
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let changed = self.session.as_mut().is_some_and(|session| {
            session
                .transform
                .zoom_by(factor, Point::default(), native.size, viewport)
        });
        if changed {
            self.settle_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
    }

    fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_dialog() {
            return;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.compare.is_some())
        {
            let changed = self
                .compare_state
                .as_ref()
                .is_some_and(|state| state.update(cx, |state, cx| state.reset_view(cx)));
            if changed {
                self.arm_chrome_timer(window, cx);
                cx.notify();
            }
            return;
        }
        let changed = self.session.as_mut().is_some_and(|session| {
            if session.transform == ViewerTransform::fit() {
                return false;
            }
            session.transform = ViewerTransform::fit();
            true
        });
        if changed {
            self.update_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
    }

    fn compare_native(&self, window: &Window, cx: &App) -> Option<GeometrySize<f32>> {
        let session = self.session.as_ref()?;
        let pair = session.compare.as_ref()?;
        let layout = layout_for(
            session.window_viewport,
            false,
            self.filmstrip_allowed(session),
            stage_inset(cx),
        );
        let scale = window.scale_factor();
        let (before_presentation, _) =
            self.compare_presentations(pair, &layout, session.compare_mode, scale, cx);
        let native = viewer_native(&pair.before, before_presentation.as_ref(), scale)?;
        native.measurable.then_some(native.size)
    }

    fn fullscreen_layout(&self, session: &ViewerSession, cx: &App) -> ViewerLayout {
        layout_for(
            session.window_viewport,
            session.info_open && session.compare.is_none(),
            self.filmstrip_allowed(session),
            stage_inset(cx),
        )
    }

    fn session_layout(
        &self,
        session: &ViewerSession,
        native: Option<NativeExtent>,
        cx: &App,
    ) -> ViewerLayout {
        match session.mode {
            MediaPreviewMode::Fullscreen => self.fullscreen_layout(session, cx),
            MediaPreviewMode::Dialog => dialog_layout_for(
                session.window_viewport,
                session
                    .items
                    .get(session.index)
                    .map(MediaItem::asset_type)
                    .unwrap_or(AssetType::Image),
                native,
                cx.global::<AppTheme>(),
            ),
        }
    }

    fn presentation_for(
        &self,
        session: &ViewerSession,
        request: &ThumbnailRequest,
        cx: &App,
    ) -> Option<ThumbnailPresentation> {
        let cache = self.cache.as_ref().map(|cache| cache.read(cx));
        let cached = cache.map(|cache| cache.presentation(request));
        let ready = cached
            .as_ref()
            .is_some_and(|presentation| presentation.image().is_some());
        if cache.is_some_and(|cache| {
            cache.has_failed(&request.item) || (ready && cache.is_settled(request))
        }) {
            return cached;
        }
        let width = |presentation: &ThumbnailPresentation| {
            presentation.image().map(|image| image.size(0).width)
        };
        session
            .origin
            .as_ref()
            .filter(|origin| origin.item_id() == request.item.id())
            .and_then(|origin| origin.presentation.clone())
            .filter(|shown| {
                width(shown).is_some() && width(shown) >= cached.as_ref().and_then(width)
            })
            .or(cached)
    }

    fn current_request(
        &self,
        session: &ViewerSession,
        scale: f32,
        cx: &App,
    ) -> Option<ThumbnailRequest> {
        let item = session.items.get(session.index)?;
        let viewport = self.fullscreen_layout(session, cx).center.size;
        let fitted = request_for(item, viewport, scale, DecodeTier::Viewer);
        let known = self.presentation_for(session, &fitted, cx);
        let displayed = viewer_native(item, known.as_ref(), scale).and_then(|native| {
            session.transform.displayed(
                native.size,
                GeometrySize {
                    width: viewport.width.as_f32(),
                    height: viewport.height.as_f32(),
                },
            )
        });
        Some(match displayed {
            Some((size, _)) => request_for(
                item,
                GeometrySize {
                    width: px(size.width.max(1.)),
                    height: px(size.height.max(1.)),
                },
                scale,
                DecodeTier::Viewer,
            ),
            None => fitted,
        })
    }

    fn current_presentation(
        &self,
        session: &ViewerSession,
        scale: f32,
        cx: &App,
    ) -> Option<ThumbnailPresentation> {
        self.presentation_for(session, &self.current_request(session, scale, cx)?, cx)
    }

    fn requests(
        &self,
        session: &ViewerSession,
        scale: f32,
        cx: &App,
    ) -> (Vec<ThumbnailRequest>, Vec<ThumbnailRequest>) {
        let info_open = session.info_open && session.compare.is_none();
        let filmstrip = self.filmstrip_allowed(session);
        let layout = layout_for(
            session.window_viewport,
            info_open,
            filmstrip,
            stage_inset(cx),
        );
        if let Some(pair) = session.compare.as_ref() {
            let gap = cx.global::<AppTheme>().style.space.control_gap.as_f32();
            let width = match session.compare_mode {
                CompareMode::SideBySide => ((layout.center.size.width.as_f32() - gap) / 2.).max(1.),
                CompareMode::Slider => layout.center.size.width.as_f32().max(1.),
            };
            let plane = GeometrySize {
                width: px(width),
                height: layout.center.size.height,
            };
            let before = request_for(&pair.before, plane, scale, DecodeTier::Viewer);
            let after = request_for(&pair.after, plane, scale, DecodeTier::Viewer);
            let plan = compare_interest(0, 1);
            let visible = plan
                .visible
                .into_iter()
                .filter_map(|index| match index {
                    0 => Some(before.clone()),
                    1 => Some(after.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            return (visible, Vec::new());
        }
        let Some(current) = self.current_request(session, scale, cx) else {
            return (Vec::new(), Vec::new());
        };
        let settled = self
            .cache
            .as_ref()
            .is_none_or(|cache| cache.read(cx).is_settled(&current));
        if !settled {
            return (vec![current], Vec::new());
        }
        let gap = cx.global::<AppTheme>().style.space.control_gap;
        let sizes = strip_widths(&session.items, gap);
        let strip = if filmstrip && session.mode == MediaPreviewMode::Fullscreen {
            let viewport = session.strip_viewport.map(Pixels::as_f32).unwrap_or(
                layout
                    .filmstrip
                    .map(|strip| strip.size.width.as_f32())
                    .unwrap_or(0.),
            );
            let widths: Vec<f32> = sizes.iter().map(|size| size.width.as_f32()).collect();
            Some(strip_range(
                &widths,
                viewport,
                session.strip_offset.as_f32(),
            ))
        } else {
            None
        };
        let plan = single_interest(session.items.len(), session.index, strip.clone());
        let visible = plan
            .visible
            .iter()
            .filter_map(|index| {
                if *index == session.index {
                    return Some(current.clone());
                }
                let item = session.items.get(*index)?;
                Some(request_for(
                    item,
                    layout.center.size,
                    scale,
                    DecodeTier::Viewer,
                ))
            })
            .collect();
        let prefetch = plan
            .prefetch
            .iter()
            .filter_map(|index| {
                let item = session.items.get(*index)?;
                let size = sizes
                    .get(*index)
                    .map(|size| GeometrySize {
                        width: (size.width - gap).max(px(FILMSTRIP_MIN_WIDTH)),
                        height: size.height,
                    })
                    .unwrap_or(GeometrySize {
                        width: px(FILMSTRIP_MIN_WIDTH),
                        height: px(FILMSTRIP_FRAME_HEIGHT),
                    });
                Some(request_for(item, size, scale, DecodeTier::Thumbnail))
            })
            .collect();
        (visible, prefetch)
    }

    fn filmstrip_allowed(&self, session: &ViewerSession) -> bool {
        filmstrip_allowed_for(session.window_viewport, session.compare.is_some())
    }

    fn settle_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let delay = cx.global::<AppTheme>().style.motion.normal;
        self.interest_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Err(error) = this.update_in(cx, |viewer, window, cx| {
                viewer.update_interest(window, cx);
            }) {
                logging::debug!(reason = %error, "media viewer zoom request dropped");
            }
        }));
    }

    fn update_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.interest_task = None;
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(cache) = self.cache.clone() else {
            return;
        };
        let scale = window.scale_factor();
        let (visible, prefetch) = self.requests(session, scale, cx);
        cache.update(cx, |cache, cx| {
            cache.replace_interest(visible, prefetch, window, cx);
        });
    }

    fn clear_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cache) = self.cache.clone() else {
            return;
        };
        cache.update(cx, |cache, cx| {
            cache.replace_interest(Vec::new(), Vec::new(), window, cx);
        });
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_player(cx);
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let phase = session.phase;
        if matches!(phase, ViewerPhase::ClosePriming | ViewerPhase::Closing) {
            return;
        }
        let item = session.items.get(session.index);
        let item_unchanged = session
            .origin
            .as_ref()
            .zip(item)
            .is_some_and(|(origin, item)| origin.item_id() == item.id());
        let single_mode = session.compare.is_none();
        let cached = item.and_then(|item| {
            self.cache
                .as_ref()
                .and_then(|cache| cache.read(cx).best_contained(item))
        });
        let close_sprite = session.sprite.clone().or_else(|| {
            cached
                .as_ref()
                .and_then(|presentation| presentation.image().cloned())
        });
        let raster_available = close_sprite.is_some();
        let resolved = session
            .origin
            .as_ref()
            .filter(|_| item_unchanged)
            .and_then(|origin| origin.resolve(window, cx));
        let scale = window.scale_factor();
        let native = item.and_then(|item| viewer_native(item, cached.as_ref(), scale));
        let layout = self.session_layout(session, native, cx);
        let current_rect = frame_bounds(native, layout.center, session.transform);
        let origin_visible =
            resolved.is_some_and(|bounds| visible_origin(bounds, window.fully_visible_bounds()));
        let raster_intersects = current_rect.intersects(&Bounds::new(
            Point {
                x: px(0.),
                y: px(0.),
            },
            session.window_viewport,
        ));
        let reverse = reversed_transition_allowed(ReverseCheck {
            item_unchanged,
            origin_visible,
            raster_available,
            single_mode,
            raster_intersects,
        }) && matches!(phase, ViewerPhase::Open)
            && session.mode == MediaPreviewMode::Fullscreen;
        {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            session.reverse_close = reverse;
            session.close_from = Some(current_rect);
            session.close_to = resolved;
            session.sprite = close_sprite;
            session.phase = ViewerPhase::ClosePriming;
            session.chrome_visible = false;
            session.drag = None;
        }
        if let Some(state) = self.compare_state.clone() {
            state.update(cx, |state, cx| state.end_drag(cx));
        }
        self.reconcile_hover_regions(window, cx);
        self.cancel_chrome_timer();
        cx.notify();
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        self.cancel_chrome_timer();
        self.interest_task = None;
        self.clear_interest(window, cx);
        if let Some(cache) = self.cache.clone() {
            cache.update(cx, |cache, cx| cache.clear(cx));
        }
        self.raster_fade
            .update(cx, |fade, cx| fade.clear(Some(&mut *window), cx));
        let placeholder = session
            .origin
            .as_mut()
            .and_then(|origin| origin.presentation.take())
            .and_then(ThumbnailPresentation::into_image);
        for image in [session.sprite.take(), placeholder].into_iter().flatten() {
            drop_if_unique(image, Some(&mut *window), cx);
        }
        self.hover = HoverRegions::default();
        if let Some(origin) = session.origin {
            origin.restore_focus(window, cx);
        } else if let Some(focus) = session.restore_focus.and_then(|focus| focus.upgrade()) {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn finish_close_for(&mut self, generation: u64, window: &mut Window, cx: &mut Context<Self>) {
        let closing = self.session.as_ref().is_some_and(|session| {
            session.generation == generation && session.phase == ViewerPhase::Closing
        });
        if closing {
            self.finish_close(window, cx);
        }
    }

    fn advance_phase(
        &mut self,
        generation: u64,
        expected: ViewerPhase,
        next: ViewerPhase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut opened = false;
        {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            if session.generation != generation || session.phase != expected {
                return;
            }
            session.phase = next;
            match next {
                ViewerPhase::Opening => {
                    self.focus.focus(window, cx);
                }
                ViewerPhase::Open => {
                    session.sprite = None;
                    session.chrome_visible = true;
                    self.focus.focus(window, cx);
                    opened = true;
                }
                ViewerPhase::OpenPriming | ViewerPhase::ClosePriming | ViewerPhase::Closing => {}
            }
        }
        if opened {
            self.arm_chrome_timer(window, cx);
        }
        cx.notify();
    }

    fn observe_viewport(
        &mut self,
        generation: u64,
        viewport: GeometrySize<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let phase = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            if session.generation != generation {
                return;
            }
            if session.window_viewport == viewport {
                return;
            }
            session.window_viewport = viewport;
            session.filmstrip_centered = None;
            session.phase
        };
        self.reconcile_hover_regions(window, cx);
        match phase {
            ViewerPhase::OpenPriming | ViewerPhase::Opening => {
                self.advance_phase(generation, phase, ViewerPhase::Open, window, cx);
            }
            ViewerPhase::ClosePriming | ViewerPhase::Closing => self.finish_close(window, cx),
            ViewerPhase::Open => {
                self.update_interest(window, cx);
                cx.notify();
            }
        }
    }

    fn observe_strip(
        &mut self,
        generation: u64,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = -self.filmstrip_scroll.offset().x;
        let viewport = bounds.size.width;
        let changed = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            if session.generation != generation {
                return;
            }
            let changed =
                session.strip_offset != offset || session.strip_viewport != Some(viewport);
            session.strip_offset = offset;
            session.strip_viewport = Some(viewport);
            if session.filmstrip_centered != Some(session.index) {
                session.filmstrip_centered = Some(session.index);
                self.filmstrip_scroll
                    .scroll_to_item(session.index, ScrollStrategy::Center);
            }
            changed
        };
        if changed {
            self.update_interest(window, cx);
        }
    }

    fn arm_chrome_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_chrome_timer();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if session.phase != ViewerPhase::Open
            || session.mode == MediaPreviewMode::Dialog
            || !session.chrome_visible
            || !window.is_window_active()
        {
            return;
        }
        let control_focused = window
            .focused(cx)
            .is_some_and(|focused| focused != self.focus);
        let compare_dragging = self
            .compare_state
            .as_ref()
            .is_some_and(|state| state.read(cx).is_dragging());
        if self.chrome_hovered() || session.drag.is_some() || compare_dragging || control_focused {
            return;
        }
        self.chrome_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CHROME_TIMEOUT).await;
            if let Err(error) = this.update_in(cx, |viewer, window, cx| {
                viewer.chrome_timeout(window, cx);
            }) {
                logging::debug!(reason = %error, "media viewer chrome timer dropped");
            }
        }));
    }

    fn cancel_chrome_timer(&mut self) {
        self.chrome_task = None;
    }

    fn chrome_timeout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            if let Some(session) = self.session.as_mut() {
                session.chrome_visible = false;
            }
            cx.notify();
            return;
        }
        let control_focused = window
            .focused(cx)
            .is_some_and(|focused| focused != self.focus);
        let dragging = self
            .session
            .as_ref()
            .is_some_and(|session| session.drag.is_some())
            || self
                .compare_state
                .as_ref()
                .is_some_and(|state| state.read(cx).is_dragging());
        let phase_open = self
            .session
            .as_ref()
            .is_some_and(|session| session.phase == ViewerPhase::Open);
        let visible = self
            .session
            .as_ref()
            .is_some_and(|session| session.chrome_visible);
        if !chrome_should_hide(
            window.is_window_active(),
            phase_open,
            visible,
            dragging,
            self.chrome_hovered(),
            control_focused,
        ) {
            return;
        }
        if let Some(session) = self.session.as_mut() {
            session.chrome_visible = false;
        }
        cx.notify();
    }

    fn filmstrip_visible(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session.mode == MediaPreviewMode::Fullscreen && self.filmstrip_allowed(session)
        })
    }

    fn nav_visible(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session.phase == ViewerPhase::Open
                && session.compare.is_none()
                && session.items.len() > 1
        })
    }

    fn chrome_hovered(&self) -> bool {
        self.hover
            .chrome_hovered(self.filmstrip_visible(), self.nav_visible())
    }

    fn nav_hovered(&self) -> bool {
        self.hover.nav_hovered(self.nav_visible())
    }

    fn set_hover_region(
        &mut self,
        region: HoverRegion,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filmstrip_visible = self.filmstrip_visible();
        let nav_visible = self.nav_visible();
        if hovered && !region.available(filmstrip_visible, nav_visible) {
            return;
        }
        let chrome_was = self.hover.chrome_hovered(filmstrip_visible, nav_visible);
        let nav_was = self.hover.nav_hovered(nav_visible);
        self.hover.set(region, hovered);
        let chrome_is = self.hover.chrome_hovered(filmstrip_visible, nav_visible);
        let nav_is = self.hover.nav_hovered(nav_visible);
        self.apply_hover_transition(chrome_was, chrome_is, nav_was, nav_is, window, cx);
    }

    fn reconcile_hover_regions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let filmstrip_visible = self.filmstrip_visible();
        let nav_visible = self.nav_visible();
        let chrome_was = self.hover.any();
        let nav_was = self.hover.any_nav();
        if !self.hover.clear_unavailable(filmstrip_visible, nav_visible) {
            return;
        }
        let chrome_is = self.hover.chrome_hovered(filmstrip_visible, nav_visible);
        let nav_is = self.hover.nav_hovered(nav_visible);
        self.apply_hover_transition(chrome_was, chrome_is, nav_was, nav_is, window, cx);
    }

    fn apply_hover_transition(
        &mut self,
        chrome_was: bool,
        chrome_is: bool,
        nav_was: bool,
        nav_is: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if nav_was != nav_is {
            cx.notify();
        }
        if chrome_was == chrome_is {
            return;
        }
        if chrome_is {
            self.reveal_chrome(window, cx);
            self.cancel_chrome_timer();
        } else {
            self.arm_chrome_timer(window, cx);
        }
    }

    fn reveal_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.phase != ViewerPhase::Open)
        {
            return;
        }
        let changed = self.session.as_mut().is_some_and(|session| {
            if session.chrome_visible {
                return false;
            }
            session.chrome_visible = true;
            true
        });
        if changed {
            self.arm_chrome_timer(window, cx);
            cx.notify();
        } else {
            self.arm_chrome_timer(window, cx);
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phase) = self.session.as_ref().map(|session| session.phase) else {
            return;
        };
        if matches!(phase, ViewerPhase::Closing | ViewerPhase::ClosePriming) {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
            }
            return;
        }
        let chrome_was_hidden = !self
            .session
            .as_ref()
            .is_some_and(|session| session.chrome_visible);
        self.reveal_chrome(window, cx);
        let key = event.keystroke.key.as_str();
        if key == "tab" {
            if chrome_was_hidden {
                let focus = self.focus.clone();
                window.defer(cx, move |window, cx| focus.focus(window, cx));
                cx.stop_propagation();
            }
            return;
        }
        let compare_open = self
            .session
            .as_ref()
            .is_some_and(|session| session.compare.is_some());
        let in_dialog = self.in_dialog();
        let returns_to_dialog = self
            .session
            .as_ref()
            .is_some_and(|session| session.returns_to_dialog);
        let compare_from_viewer = self
            .session
            .as_ref()
            .is_some_and(|session| session.compare_from_viewer);
        let compare_dragging = self
            .compare_state
            .as_ref()
            .is_some_and(|state| state.read(cx).is_dragging());
        let dragging = self
            .session
            .as_ref()
            .is_some_and(|session| session.drag.is_some());
        let modifiers = &event.keystroke.modifiers;
        let plain = !modifiers.modified();
        let zoom_shortcut =
            plain || (modifiers.secondary(cx) && !modifiers.alt && !modifiers.shift);
        match key {
            "escape" if plain => {
                if dragging {
                    if let Some(session) = self.session.as_mut() {
                        session.drag = None;
                    }
                    self.arm_chrome_timer(window, cx);
                    cx.notify();
                } else if compare_dragging {
                    if let Some(state) = self.compare_state.clone() {
                        state.update(cx, |state, cx| state.end_drag(cx));
                    }
                    self.arm_chrome_timer(window, cx);
                    cx.notify();
                } else if compare_open && compare_from_viewer {
                    self.exit_compare(window, cx);
                } else if !in_dialog && !compare_open && returns_to_dialog {
                    self.set_preview_mode(MediaPreviewMode::Dialog, window, cx);
                } else {
                    self.request_close(window, cx);
                }
                cx.stop_propagation();
            }
            "left" | "right" if plain => {
                if phase == ViewerPhase::Open {
                    let delta = if key == "left" { -1 } else { 1 };
                    self.navigate(delta, window, cx);
                }
                cx.stop_propagation();
            }
            "=" | "+"
                if zoom_shortcut
                    || (modifiers.shift
                        && !modifiers.control
                        && !modifiers.platform
                        && !modifiers.alt) =>
            {
                self.adjust_zoom(ZOOM_STEP, window, cx);
                cx.stop_propagation();
            }
            "-" if zoom_shortcut => {
                self.adjust_zoom(1. / ZOOM_STEP, window, cx);
                cx.stop_propagation();
            }
            "0" if zoom_shortcut => {
                self.reset_zoom(window, cx);
                cx.stop_propagation();
            }
            "1" if plain => {
                self.zoom_native(window, cx);
                cx.stop_propagation();
            }
            "f" if plain => {
                self.set_preview_mode(
                    match in_dialog {
                        true => MediaPreviewMode::Fullscreen,
                        false => MediaPreviewMode::Dialog,
                    },
                    window,
                    cx,
                );
                cx.stop_propagation();
            }
            "i" if plain => {
                if !compare_open && !in_dialog {
                    self.toggle_info(window, cx);
                }
                cx.stop_propagation();
            }
            "c" if plain => {
                if !in_dialog {
                    self.toggle_compare(window, cx);
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn zoom_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_dialog() {
            return;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.compare.is_some())
        {
            let Some(native) = self.compare_native(window, cx) else {
                return;
            };
            let changed = self.compare_state.as_ref().is_some_and(|state| {
                state.update(cx, |state, cx| state.zoom_to_native(true, native, cx))
            });
            if changed {
                self.arm_chrome_timer(window, cx);
                cx.notify();
            }
            return;
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let scale = window.scale_factor();
        let layout = self.fullscreen_layout(session, cx);
        let Some(item) = session.items.get(session.index) else {
            return;
        };
        let presentation = self.current_presentation(session, scale, cx);
        let Some(native) = viewer_native(item, presentation.as_ref(), scale) else {
            return;
        };
        if !native.measurable || item.asset_type() != AssetType::Image {
            return;
        }
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let changed = self.session.as_mut().is_some_and(|session| {
            session
                .transform
                .zoom_to(1., Point::default(), native.size, viewport)
        });
        if changed {
            self.update_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
    }

    fn center_geometry(&self, window: &Window, cx: &App) -> Option<CenterGeometry> {
        let session = self.session.as_ref()?;
        let item = session.items.get(session.index)?.clone();
        let presentation = self.current_presentation(session, window.scale_factor(), cx);
        let native = viewer_native(&item, presentation.as_ref(), window.scale_factor());
        let layout = self.session_layout(session, native, cx);
        Some(CenterGeometry {
            layout,
            item,
            native,
        })
    }

    fn on_center_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(CenterGeometry {
            layout,
            item,
            native,
            ..
        }) = self.center_geometry(window, cx)
        else {
            return;
        };
        if self.session.as_ref().is_some_and(|session| {
            session.phase != ViewerPhase::Open
                || session.compare.is_some()
                || session.mode == MediaPreviewMode::Dialog
        }) {
            return;
        }
        let Some(native) = native else {
            return;
        };
        if !native.measurable || item.asset_type() != AssetType::Image {
            return;
        }
        let theme = cx.global::<AppTheme>().clone();
        let line_height = theme
            .style
            .typography(TypographyRole::Body, theme.style.default_size)
            .line_height;
        let zoom_modifier = event.modifiers.secondary(cx);
        let delta = if zoom_modifier {
            event.delta.pixel_delta(line_height)
        } else {
            event
                .delta
                .pixel_delta_for_viewport(line_height, layout.center.size)
        };
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let pointer = Point {
            x: event.position.x.as_f32() - layout.center.origin.x.as_f32(),
            y: event.position.y.as_f32() - layout.center.origin.y.as_f32(),
        };
        let anchor = Point {
            x: pointer.x - viewport.width / 2.,
            y: pointer.y - viewport.height / 2.,
        };
        let transform = self
            .session
            .as_ref()
            .map(|session| session.transform)
            .unwrap_or_default();
        let action = wheel_action(
            &transform,
            WheelInput {
                delta: Point {
                    x: delta.x.as_f32(),
                    y: delta.y.as_f32(),
                },
                zoom_modifier,
                modified: event.modifiers.modified(),
                line_height: line_height.as_f32(),
                pointer: anchor,
            },
            native.size,
            viewport,
        );
        let changed = match action {
            WheelAction::Ignore => false,
            WheelAction::Pan(pan) => self
                .session
                .as_mut()
                .is_some_and(|session| session.transform.pan_by(pan, native.size, viewport)),
            WheelAction::Zoom { factor, anchor } => self.session.as_mut().is_some_and(|session| {
                session
                    .transform
                    .zoom_by(factor, anchor, native.size, viewport)
            }),
        };
        if changed {
            if matches!(action, WheelAction::Zoom { .. }) {
                self.settle_interest(window, cx);
            }
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
        if !matches!(action, WheelAction::Ignore) {
            cx.stop_propagation();
        }
    }

    fn on_center_pinch(&mut self, event: &PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.as_ref().is_some_and(|session| {
            session.phase != ViewerPhase::Open
                || session.compare.is_some()
                || session.mode == MediaPreviewMode::Dialog
        }) {
            return;
        }
        let Some(CenterGeometry {
            layout,
            item,
            native,
            ..
        }) = self.center_geometry(window, cx)
        else {
            return;
        };
        let Some(native) = native else {
            return;
        };
        if !native.measurable || item.asset_type() != AssetType::Image {
            return;
        }
        let factor = 1. + event.delta;
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let anchor = Point {
            x: event.position.x.as_f32() - layout.center.origin.x.as_f32() - viewport.width / 2.,
            y: event.position.y.as_f32() - layout.center.origin.y.as_f32() - viewport.height / 2.,
        };
        let changed = self.session.as_mut().is_some_and(|session| {
            session
                .transform
                .zoom_by(factor, anchor, native.size, viewport)
        });
        if changed {
            self.settle_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn on_center_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(CenterGeometry {
            layout,
            item,
            native,
            ..
        }) = self.center_geometry(window, cx)
        else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.phase != ViewerPhase::Open
            || session.compare.is_some()
            || session.mode == MediaPreviewMode::Dialog
        {
            return;
        }
        let Some(native) = native else {
            return;
        };
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let pannable = item.asset_type() == AssetType::Image
            && native.measurable
            && session.transform.pan_allowed(native.size, viewport);
        session.drag = Some(DragState {
            start: event.position,
            last: event.position,
            moved: false,
            pannable,
        });
        window.focus(&self.focus, cx);
    }

    fn on_center_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_chrome(window, cx);
        let Some(CenterGeometry {
            layout,
            item,
            native,
            ..
        }) = self.center_geometry(window, cx)
        else {
            return;
        };
        let Some(native) = native else {
            return;
        };
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let changed = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            let Some(mut drag) = session.drag else {
                return;
            };
            if event.pressed_button != Some(MouseButton::Left) {
                session.drag = None;
                return;
            }
            if !drag.pannable {
                return;
            }
            let delta = Point {
                x: event.position.x - drag.last.x,
                y: event.position.y - drag.last.y,
            };
            let moved = drag.moved
                || (event.position.x - drag.start.x).as_f32().abs() >= DRAG_THRESHOLD
                || (event.position.y - drag.start.y).as_f32().abs() >= DRAG_THRESHOLD;
            if !moved {
                return;
            }
            drag.moved = true;
            drag.last = event.position;
            session.drag = Some(drag);
            if item.asset_type() != AssetType::Image {
                return;
            }
            session.transform.pan_by(
                Point {
                    x: delta.x.as_f32(),
                    y: delta.y.as_f32(),
                },
                native.size,
                viewport,
            )
        };
        if changed {
            cx.notify();
        }
    }

    fn on_center_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CenterGeometry {
            layout,
            item,
            native,
            ..
        }) = self.center_geometry(window, cx)
        else {
            return;
        };
        let (Some(native), Some(drag)) = (
            native,
            self.session.as_ref().and_then(|session| session.drag),
        ) else {
            if let Some(session) = self.session.as_mut() {
                session.drag = None;
            }
            self.arm_chrome_timer(window, cx);
            return;
        };
        if let Some(session) = self.session.as_mut() {
            session.drag = None;
        }
        self.arm_chrome_timer(window, cx);
        if item.asset_type() != AssetType::Image
            || !native.measurable
            || event.click_count < 2
            || drag.moved
        {
            return;
        }
        let viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let anchor = Point {
            x: event.position.x.as_f32() - layout.center.origin.x.as_f32() - viewport.width / 2.,
            y: event.position.y.as_f32() - layout.center.origin.y.as_f32() - viewport.height / 2.,
        };
        let changed = self.session.as_mut().is_some_and(|session| {
            session
                .transform
                .toggle_native(anchor, native.size, viewport, native.measurable)
        });
        if changed {
            self.update_interest(window, cx);
            self.arm_chrome_timer(window, cx);
            cx.notify();
        }
    }

    fn on_center_up_out(
        &mut self,
        _event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.session.as_mut() {
            session.drag = None;
        }
        self.arm_chrome_timer(window, cx);
    }

    fn reveal_current(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.app.clone() else {
            return;
        };
        let Some((generation, item_id, target)) = self.session.as_ref().and_then(|session| {
            let item = session.items.get(session.index)?;
            let target = item.reveal().cloned()?;
            Some((session.generation, item.id().clone(), target))
        }) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = match target {
                RevealTarget::Asset(path) => match app.asset_file_source(&path).await {
                    Ok(source) => {
                        let absolute = source.absolute_path().to_path_buf();
                        app.reveal_storage_path(absolute).await
                    }
                    Err(error) => Err(error),
                },
                RevealTarget::ProjectFile(path) => app.reveal_project_entry(&path).await,
            };
            let code = result
                .err()
                .map(|error| SharedString::from(error.code().as_str().to_owned()));
            if let Err(error) = this.update(cx, |viewer, cx| {
                let Some(session) = viewer.session.as_mut() else {
                    return;
                };
                if session.generation != generation
                    || session
                        .items
                        .get(session.index)
                        .is_none_or(|item| item.id() != &item_id)
                {
                    return;
                }
                session.reveal_error = code;
                cx.notify();
            }) {
                logging::debug!(reason = %error, "media viewer reveal result dropped");
            }
        })
        .detach();
    }

    fn backdrop_layer(
        &self,
        theme: &AppTheme,
        backdrop: MediaBackdrop,
        opacity: f32,
    ) -> AnyElement {
        let base = match backdrop {
            MediaBackdrop::Checker => theme.media_checker_base(),
            MediaBackdrop::Dark | MediaBackdrop::Light | MediaBackdrop::Gray => {
                theme.media_backdrop(backdrop)
            }
        };
        div()
            .absolute()
            .inset_0()
            .bg(base)
            .opacity(opacity)
            .when(backdrop == MediaBackdrop::Checker, |layer| {
                layer.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(theme.media_backdrop(MediaBackdrop::Checker)),
                )
            })
            .into_any_element()
    }

    fn sprite_element(
        &self,
        sprite: &Arc<RenderImage>,
        bounds: Bounds<Pixels>,
        aspect: f32,
        opacity: f32,
    ) -> AnyElement {
        let bounds_w = bounds.size.width.as_f32();
        let bounds_h = bounds.size.height.as_f32();
        let (draw_w, draw_h) =
            if aspect.is_finite() && aspect > 0. && bounds_w > 0. && bounds_h > 0. {
                let fit_w = bounds_h * aspect;
                if fit_w <= bounds_w {
                    (fit_w, bounds_h)
                } else {
                    (bounds_w, bounds_w / aspect)
                }
            } else {
                (bounds_w, bounds_h)
            };
        div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .overflow_hidden()
            .opacity(opacity)
            .child(
                div()
                    .absolute()
                    .left(px(((bounds_w - draw_w) / 2.).max(0.)))
                    .top(px(((bounds_h - draw_h) / 2.).max(0.)))
                    .w(px(draw_w))
                    .h(px(draw_h))
                    .child(img(sprite.clone()).size_full().object_fit(ObjectFit::Fill)),
            )
            .into_any_element()
    }

    fn merged_item(
        &self,
        item: &MediaItem,
        presentation: Option<&ThumbnailPresentation>,
    ) -> MediaItem {
        merge_info_item(item, presentation)
    }

    #[cfg(test)]
    pub(crate) fn current_item(&self) -> Option<&MediaItem> {
        let session = self.session.as_ref()?;
        session.items.get(session.index)
    }

    #[cfg(test)]
    fn start_for_test(
        &mut self,
        items: Vec<MediaItem>,
        index: usize,
        origin: Option<ViewerOrigin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_for_test_in(
            MediaPreviewMode::Fullscreen,
            items,
            index,
            origin,
            window,
            cx,
        );
    }

    #[cfg(test)]
    fn start_for_test_in(
        &mut self,
        mode: MediaPreviewMode,
        items: Vec<MediaItem>,
        index: usize,
        origin: Option<ViewerOrigin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_session(
            SessionRequest {
                app: None,
                items,
                index,
                origin,
                compare: None,
                mode,
            },
            window,
            cx,
        );
    }
}

impl RootPlugin for MediaViewer {
    fn has_open_layers(&self, _cx: &App) -> bool {
        self.session.is_some()
    }
}

impl Render for MediaViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.global::<AppTheme>().clone();
        let scale = window.scale_factor();
        let generation = session.generation;
        let phase = session.phase;
        let compare = session.compare.clone();
        let in_dialog = session.mode == MediaPreviewMode::Dialog;
        let Some(item) = session.items.get(session.index).cloned() else {
            return div().into_any_element();
        };
        let presentation = self.current_presentation(session, scale, cx);
        let native = viewer_native(&item, presentation.as_ref(), scale);
        let layout = self.session_layout(session, native, cx);
        let compare_presentations = compare
            .as_ref()
            .map(|pair| self.compare_presentations(pair, &layout, session.compare_mode, scale, cx));
        let aspect = aspect_of(native, presentation.as_ref());
        let transform = session.transform;
        let frame = frame_bounds(native, layout.center, transform);
        let center_relative = Bounds::new(
            Point {
                x: px(frame.origin.x.as_f32() - layout.center.origin.x.as_f32()),
                y: px(frame.origin.y.as_f32() - layout.center.origin.y.as_f32()),
            },
            frame.size,
        );
        let backdrop = self.backdrop.unwrap_or(match theme.mode {
            ResolvedMode::Dark => MediaBackdrop::Dark,
            ResolvedMode::Light => MediaBackdrop::Light,
        });
        let opened = phase == ViewerPhase::Open;
        let chrome_visible = session.chrome_visible;
        let active = window.is_window_active();
        let spatial_duration = if active {
            MotionDuration::Slow
        } else {
            MotionDuration::Instant
        };
        let backdrop_duration = if active {
            MotionDuration::Normal
        } else {
            MotionDuration::Instant
        };
        let close_fade_duration = if active {
            MotionDuration::Fast
        } else {
            MotionDuration::Instant
        };
        let chrome_duration = if !active || (cx.reduce_motion() && !chrome_visible) {
            MotionDuration::Instant
        } else if chrome_visible {
            MotionDuration::Fast
        } else {
            MotionDuration::Normal
        };
        let chrome_opacity = motion::transition(
            ElementId::NamedInteger("media-viewer-chrome".into(), generation),
            if chrome_visible { 1. } else { 0. },
            chrome_duration,
            if chrome_visible {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
            MotionChannel::Opacity,
            window,
            cx,
        );
        let chrome_opacity = if in_dialog { 1. } else { chrome_opacity };
        let backdrop_opacity = match phase {
            ViewerPhase::OpenPriming => motion::transition(
                ElementId::NamedInteger("media-viewer-backdrop".into(), generation),
                0.,
                MotionDuration::Instant,
                MotionEasing::Enter,
                MotionChannel::Opacity,
                window,
                cx,
            ),
            ViewerPhase::Opening | ViewerPhase::Open => motion::transition(
                ElementId::NamedInteger("media-viewer-backdrop".into(), generation),
                1.,
                backdrop_duration,
                MotionEasing::Enter,
                MotionChannel::Opacity,
                window,
                cx,
            ),
            ViewerPhase::ClosePriming | ViewerPhase::Closing => 1.,
        };
        let spatial = match phase {
            ViewerPhase::OpenPriming => motion::transition(
                ElementId::NamedInteger("media-viewer-spatial".into(), generation),
                0.,
                MotionDuration::Instant,
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            ),
            ViewerPhase::Opening => motion::transition(
                ElementId::NamedInteger("media-viewer-spatial".into(), generation),
                1.,
                spatial_duration,
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            ),
            ViewerPhase::Open | ViewerPhase::ClosePriming | ViewerPhase::Closing => 1.,
        };
        let (close_progress, close_fade) = match phase {
            ViewerPhase::ClosePriming => (
                motion::transition(
                    ElementId::NamedInteger("media-viewer-close".into(), generation),
                    0.,
                    MotionDuration::Instant,
                    MotionEasing::Move,
                    MotionChannel::Spatial,
                    window,
                    cx,
                ),
                motion::transition(
                    ElementId::NamedInteger("media-viewer-close-fade".into(), generation),
                    1.,
                    MotionDuration::Instant,
                    MotionEasing::Exit,
                    MotionChannel::Opacity,
                    window,
                    cx,
                ),
            ),
            ViewerPhase::Closing => (
                motion::transition(
                    ElementId::NamedInteger("media-viewer-close".into(), generation),
                    1.,
                    spatial_duration,
                    MotionEasing::Move,
                    MotionChannel::Spatial,
                    window,
                    cx,
                ),
                motion::transition(
                    ElementId::NamedInteger("media-viewer-close-fade".into(), generation),
                    0.,
                    close_fade_duration,
                    MotionEasing::Exit,
                    MotionChannel::Opacity,
                    window,
                    cx,
                ),
            ),
            ViewerPhase::OpenPriming | ViewerPhase::Opening | ViewerPhase::Open => (0., 1.),
        };
        let reverse = session.reverse_close && !cx.reduce_motion();
        let open_fade = motion::transition(
            ElementId::NamedInteger("media-viewer-open-fade".into(), generation),
            if phase == ViewerPhase::OpenPriming && session.origin_rect.is_none() {
                0.
            } else {
                1.
            },
            close_fade_duration,
            MotionEasing::Enter,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let sprite_bounds = match phase {
            ViewerPhase::OpenPriming | ViewerPhase::Opening => session
                .origin_rect
                .map(|origin| lerp_bounds(origin, frame, spatial)),
            ViewerPhase::ClosePriming | ViewerPhase::Closing if reverse => session
                .close_from
                .zip(session.close_to)
                .map(|(from, to)| lerp_bounds(from, to, close_progress)),
            ViewerPhase::Open | ViewerPhase::Closing | ViewerPhase::ClosePriming => None,
        };
        let sprite = session.sprite.clone().filter(|_| sprite_bounds.is_some());
        let frame_opacity = match phase {
            ViewerPhase::OpenPriming | ViewerPhase::Opening => {
                if sprite.is_some() {
                    0.
                } else {
                    1.
                }
            }
            ViewerPhase::ClosePriming | ViewerPhase::Closing => {
                if reverse {
                    0.
                } else {
                    1.
                }
            }
            ViewerPhase::Open => 1.,
        };
        let commit = match phase {
            ViewerPhase::OpenPriming => Some((ViewerPhase::OpenPriming, ViewerPhase::Opening)),
            ViewerPhase::Opening
                if spatial >= 1. || (session.origin_rect.is_none() && open_fade >= 1.) =>
            {
                Some((ViewerPhase::Opening, ViewerPhase::Open))
            }
            ViewerPhase::ClosePriming => Some((ViewerPhase::ClosePriming, ViewerPhase::Closing)),
            ViewerPhase::Closing if reverse && close_progress >= 1. => {
                Some((ViewerPhase::Closing, ViewerPhase::Closing))
            }
            ViewerPhase::Closing if !reverse && close_fade <= OPACITY_EPSILON => {
                Some((ViewerPhase::Closing, ViewerPhase::Closing))
            }
            ViewerPhase::Open | ViewerPhase::Opening | ViewerPhase::Closing => None,
        };
        let finish = matches!(commit, Some((ViewerPhase::Closing, ViewerPhase::Closing)));
        let viewport_now = window.viewport_size();
        let resized = viewport_now != session.window_viewport;
        let weak = cx.entity().downgrade();

        let title: SharedString = t!("media.viewer.title").into_owned().into();
        let compare_zoom = compare.as_ref().and_then(|pair| {
            let state = self.compare_state.as_ref()?.read(cx);
            let before_presentation = compare_presentations.as_ref()?.0.as_ref();
            let native = viewer_native(&pair.before, before_presentation, scale)?;
            if !native.measurable {
                return None;
            }
            state.zoom_level(true, native.size)
        });
        let single_zoom = if compare.is_none()
            && item.asset_type() == AssetType::Image
            && native.is_some_and(|native| native.measurable)
        {
            native.filter(|_| !in_dialog).and_then(|native| {
                transform.zoom_value(
                    native.size,
                    GeometrySize {
                        width: layout.center.size.width.as_f32(),
                        height: layout.center.size.height.as_f32(),
                    },
                )
            })
        } else {
            None
        };
        let zoom_value = if compare.is_some() {
            compare_zoom
        } else {
            single_zoom
        };
        let zoom_visible = zoom_value.is_some();
        let zoom_label: SharedString = zoom_value
            .map(|zoom| format::percentage((zoom * 100.).round().clamp(0., 80000.) as u32))
            .unwrap_or_default()
            .into();
        let counter_label: SharedString = t!(
            "media.viewer.counter",
            index = format::integer((session.index + 1) as i64),
            total = format::integer(session.items.len() as i64)
        )
        .into_owned()
        .into();
        let can_compare = self.pair_indices().is_some();
        let compare_supported = item.asset_type() == AssetType::Image;
        let compare_active = compare.is_some();
        let compare_sync_label: SharedString = t!("media.viewer.compare_sync").into_owned().into();
        let queue_visible = session.items.len() > 1;
        let (prev_enabled, next_enabled) = if compare_active {
            compare_queue_steps(&session.items, session.index)
        } else {
            (session.index > 0, session.index + 1 < session.items.len())
        };
        let (fade_previous, fade_progress) = raster_fade(
            &self.raster_fade,
            session.generation,
            &item,
            presentation
                .as_ref()
                .and_then(|presentation| presentation.image()),
            phase == ViewerPhase::Open && compare.is_none() && active,
            window,
            cx,
        );

        let interactive = opened && chrome_visible;
        let queue_prev_label: SharedString = if prev_enabled {
            t!("media.viewer.previous").into_owned().into()
        } else {
            t!("media.viewer.first").into_owned().into()
        };
        let queue_next_label: SharedString = if next_enabled {
            t!("media.viewer.next").into_owned().into()
        } else {
            t!("media.viewer.last").into_owned().into()
        };
        let queue_prev = IconButton::new(
            "media-viewer-queue-prev",
            Icon::new(concept(Concept::Back)),
            queue_prev_label,
        )
        .with_size(TOP_BAR_CONTROL_SIZE)
        .disabled(!interactive || !prev_enabled)
        .on_click(cx.listener(|this, _, window, cx| {
            this.navigate(-1, window, cx);
        }));
        let queue_next = IconButton::new(
            "media-viewer-queue-next",
            Icon::new(concept(Concept::Forward)),
            queue_next_label,
        )
        .with_size(TOP_BAR_CONTROL_SIZE)
        .disabled(!interactive || !next_enabled)
        .on_click(cx.listener(|this, _, window, cx| {
            this.navigate(1, window, cx);
        }));
        let queue = div()
            .flex()
            .items_center()
            .gap(theme.style.space.control_gap)
            .when(queue_visible, |row| row.child(queue_prev))
            .child(
                typography(
                    div(),
                    TypographyRole::Metadata,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .whitespace_nowrap()
                .child(counter_label),
            )
            .when(queue_visible, |row| row.child(queue_next));

        let mode_control = {
            let (id, icon, label, mode) = match session.mode {
                MediaPreviewMode::Dialog => (
                    "media-viewer-expand",
                    Concept::EnterFullscreen,
                    t!("media.viewer.enter_fullscreen"),
                    MediaPreviewMode::Fullscreen,
                ),
                MediaPreviewMode::Fullscreen => (
                    "media-viewer-restore",
                    Concept::ExitFullscreen,
                    t!("media.viewer.exit_fullscreen"),
                    MediaPreviewMode::Dialog,
                ),
            };
            IconButton::new(id, Icon::new(concept(icon)), label.into_owned())
                .with_size(TOP_BAR_CONTROL_SIZE)
                .disabled(!interactive)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_preview_mode(mode, window, cx);
                }))
        };
        let can_zoom = |factor: f32| {
            native.is_some_and(|native| {
                let mut target = transform;
                target.zoom_by(
                    factor,
                    Point::default(),
                    native.size,
                    GeometrySize {
                        width: layout.center.size.width.as_f32(),
                        height: layout.center.size.height.as_f32(),
                    },
                )
            })
        };
        let zoom_controls = zoom_visible.then(|| {
            let zoom_button = |id: &'static str, icon: Concept, label: String, enabled: bool| {
                IconButton::new(id, Icon::new(concept(icon)), label)
                    .with_size(TOP_BAR_CONTROL_SIZE)
                    .disabled(!interactive || !enabled)
            };
            div()
                .flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .children((!compare_active).then(|| {
                    zoom_button(
                        "media-viewer-zoom-out",
                        Concept::ZoomOut,
                        t!("media.viewer.zoom_out").into_owned(),
                        can_zoom(1. / ZOOM_STEP),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.adjust_zoom(1. / ZOOM_STEP, window, cx);
                    }))
                }))
                .child(
                    typography(
                        div(),
                        TypographyRole::Metadata,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .whitespace_nowrap()
                    .child(zoom_label),
                )
                .children((!compare_active).then(|| {
                    zoom_button(
                        "media-viewer-zoom-in",
                        Concept::ZoomIn,
                        t!("media.viewer.zoom_in").into_owned(),
                        can_zoom(ZOOM_STEP),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.adjust_zoom(ZOOM_STEP, window, cx);
                    }))
                }))
                .children((!compare_active).then(|| {
                    zoom_button(
                        "media-viewer-zoom-fit",
                        Concept::Focus,
                        t!("media.viewer.zoom_fit").into_owned(),
                        transform != ViewerTransform::fit(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.reset_zoom(window, cx);
                    }))
                }))
        });
        let mut action_group: Vec<AnyElement> = Vec::new();
        if compare_active {
            let mode = session.compare_mode;
            action_group.push(
                SegmentedControl::new("media-viewer-mode", mode)
                    .item(
                        SegmentedItem::text(
                            CompareMode::SideBySide,
                            t!("media.viewer.side_by_side").into_owned(),
                        )
                        .id("media-viewer-mode-side-by-side"),
                    )
                    .item(
                        SegmentedItem::text(
                            CompareMode::Slider,
                            t!("media.viewer.slider").into_owned(),
                        )
                        .id("media-viewer-mode-slider"),
                    )
                    .on_change(cx.listener(|this, mode: &CompareMode, window, cx| {
                        this.set_compare_mode(*mode, window, cx);
                    }))
                    .with_size(TOP_BAR_CONTROL_SIZE)
                    .disabled(!interactive)
                    .into_any_element(),
            );
            action_group.push(ToolbarSeparator::new().into_any_element());
            action_group.push(
                action_button("media-viewer-exit-compare", interactive, cx)
                    .with_size(TOP_BAR_CONTROL_SIZE)
                    .ghost()
                    .tab_stop(interactive)
                    .label(t!("media.viewer.exit_compare").into_owned())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.exit_compare(window, cx);
                    }))
                    .into_any_element(),
            );
            action_group.push(ToolbarSeparator::new().into_any_element());
        } else if !in_dialog {
            if compare_supported {
                let compare_tooltip = if can_compare {
                    t!("media.viewer.compare").into_owned()
                } else {
                    t!("media.viewer.compare_unavailable").into_owned()
                };
                action_group.push(
                    action_button("media-viewer-compare", can_compare && interactive, cx)
                        .with_size(TOP_BAR_CONTROL_SIZE)
                        .ghost()
                        .label(t!("media.viewer.compare").into_owned())
                        .tooltip(compare_tooltip)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.enter_compare(window, cx);
                        }))
                        .into_any_element(),
                );
            }
            action_group.push(
                IconButton::new(
                    "media-viewer-info",
                    Icon::new(status(StatusTone::Info)),
                    t!("media.viewer.info").into_owned(),
                )
                .with_size(TOP_BAR_CONTROL_SIZE)
                .selected(session.info_open)
                .toggled(session.info_open)
                .disabled(!interactive)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_info(window, cx);
                }))
                .into_any_element(),
            );
            action_group.push(ToolbarSeparator::new().into_any_element());
        }
        let backdrop_control_label: SharedString =
            t!("media.viewer.backdrop", mode = backdrop_label(backdrop))
                .into_owned()
                .into();
        if !in_dialog {
            action_group.push(
                IconButton::new(
                    "media-viewer-backdrop",
                    Icon::new(concept(Concept::Appearance)),
                    backdrop_control_label,
                )
                .with_size(TOP_BAR_CONTROL_SIZE)
                .disabled(!interactive)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.cycle_backdrop(window, cx);
                }))
                .into_any_element(),
            );
        }
        let reveal_available = item.reveal().is_some() && self.app.is_some() && compare.is_none();
        let reveal_label: SharedString = if reveal_available {
            t!("media.viewer.reveal").into_owned().into()
        } else {
            t!("media.viewer.reveal_unavailable").into_owned().into()
        };
        if compare.is_none() && !in_dialog {
            action_group.push(
                IconButton::new(
                    "media-viewer-reveal",
                    Icon::new(concept(Concept::Reveal)),
                    reveal_label,
                )
                .with_size(TOP_BAR_CONTROL_SIZE)
                .disabled(!interactive || !reveal_available)
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.reveal_current(cx);
                }))
                .into_any_element(),
            );
        }
        if compare.is_none() {
            action_group.push(mode_control.into_any_element());
        }
        let close_label: SharedString = t!("media.viewer.close").into_owned().into();
        let close = IconButton::new(
            "media-viewer-close",
            Icon::new(concept(Concept::Close)),
            close_label,
        )
        .with_size(TOP_BAR_CONTROL_SIZE)
        .disabled(!interactive)
        .on_click(cx.listener(|this, _, window, cx| {
            this.request_close(window, cx);
        }));

        let filename: SharedString = match compare.as_ref() {
            Some(pair) => {
                let before = t!(
                    "media.viewer.compare_badge",
                    role = t!("media.viewer.original"),
                    name = pair.before.label()
                )
                .into_owned();
                let after = t!(
                    "media.viewer.compare_badge",
                    role = t!("media.viewer.result"),
                    name = pair.after.label()
                )
                .into_owned();
                t!("media.viewer.compare_title", before = before, after = after)
                    .into_owned()
                    .into()
            }
            None => item.label().clone(),
        };
        let filename_tooltip = filename.clone();
        let top_band = div()
            .id("media-viewer-top")
            .absolute()
            .top(layout.panel.origin.y)
            .left(layout.panel.origin.x)
            .w(layout.panel.size.width)
            .h(px(TOP_BAND_HEIGHT))
            .px(theme.style.space.panel_padding)
            .flex()
            .items_center()
            .gap(theme.style.space.section_gap)
            .when(!in_dialog, |band| band.bg(theme.colors.surface.raised))
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .opacity(chrome_opacity)
            .on_hover(cx.listener(|this, hovered, window, cx| {
                this.set_hover_region(HoverRegion::TopBand, *hovered, window, cx);
            }))
            .child(
                div()
                    .id("media-viewer-filename")
                    .flex_1()
                    .min_w_0()
                    .tooltip(move |window, cx| {
                        Tooltip::new(filename_tooltip.clone()).build(window, cx)
                    })
                    .child(
                        typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                            .text_color(theme.colors.text.primary)
                            .truncate()
                            .child(filename),
                    ),
            )
            .when(queue_visible || !in_dialog, |band| band.child(queue))
            .children(zoom_controls)
            .when(compare_active, |band| {
                band.child(
                    StatusBadge::new(StatusTone::Neutral, compare_sync_label)
                        .id("media-viewer-compare-sync")
                        .variant(StatusBadgeVariant::Soft),
                )
            })
            .child(ToolbarSeparator::new())
            .children(action_group)
            .child(ToolbarSeparator::new())
            .child(close);

        let prev_label: SharedString = if prev_enabled {
            t!("media.viewer.previous").into_owned().into()
        } else {
            t!("media.viewer.first").into_owned().into()
        };
        let next_label: SharedString = if next_enabled {
            t!("media.viewer.next").into_owned().into()
        } else {
            t!("media.viewer.last").into_owned().into()
        };
        let nav_visible = opened && compare.is_none() && session.items.len() > 1;
        let nav_revealed = self.nav_hovered();
        let nav_center = layout.center.origin.y.as_f32() + layout.center.size.height.as_f32() / 2.
            - NAV_HIT_SIZE / 2.;
        let nav_right = layout.stage.origin.x.as_f32() + layout.stage.size.width.as_f32();
        let prev_tooltip = prev_label.clone();
        let next_tooltip = next_label.clone();
        let prev_aria = prev_label.clone();
        let next_aria = next_label.clone();
        let prev = div()
            .id("media-viewer-prev-hover")
            .absolute()
            .left(layout.stage.origin.x + theme.style.layout.canvas_edge_margin)
            .top(px(nav_center))
            .on_hover(cx.listener(|this, hovered, window, cx| {
                this.set_hover_region(HoverRegion::Previous, *hovered, window, cx);
            }))
            .when(nav_visible, |slot| {
                slot.child(
                    div()
                        .id("media-viewer-prev-tooltip")
                        .test_support()
                        .tooltip(move |window, cx| {
                            Tooltip::new(prev_tooltip.clone()).build(window, cx)
                        })
                        .child(
                            Button::new("media-viewer-prev")
                                .with_size(ControlSize::Size(px(NAV_HIT_SIZE)))
                                .size(px(NAV_HIT_SIZE))
                                .rounded(theme.style.radius.full)
                                .disabled(!interactive || !prev_enabled)
                                .accessibility_label(prev_aria)
                                .when(!nav_revealed, |button| {
                                    button.opacity(0.).focus(|style| style.opacity(1.))
                                })
                                .icon(Icon::new(concept(Concept::Back)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.navigate(-1, window, cx);
                                })),
                        ),
                )
            });
        let next = div()
            .id("media-viewer-next-hover")
            .absolute()
            .left(px(nav_right
                - NAV_HIT_SIZE
                - theme.style.layout.canvas_edge_margin.as_f32()))
            .top(px(nav_center))
            .on_hover(cx.listener(|this, hovered, window, cx| {
                this.set_hover_region(HoverRegion::Next, *hovered, window, cx);
            }))
            .when(nav_visible, |slot| {
                slot.child(
                    div()
                        .id("media-viewer-next-tooltip")
                        .test_support()
                        .tooltip(move |window, cx| {
                            Tooltip::new(next_tooltip.clone()).build(window, cx)
                        })
                        .child(
                            Button::new("media-viewer-next")
                                .with_size(ControlSize::Size(px(NAV_HIT_SIZE)))
                                .size(px(NAV_HIT_SIZE))
                                .rounded(theme.style.radius.full)
                                .disabled(!interactive || !next_enabled)
                                .accessibility_label(next_aria)
                                .when(!nav_revealed, |button| {
                                    button.opacity(0.).focus(|style| style.opacity(1.))
                                })
                                .icon(Icon::new(concept(Concept::Forward)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.navigate(1, window, cx);
                                })),
                        ),
                )
            });

        let stage_viewport = GeometrySize {
            width: layout.center.size.width.as_f32(),
            height: layout.center.size.height.as_f32(),
        };
        let pannable = compare.is_none()
            && item.asset_type() == AssetType::Image
            && native.is_some_and(|native| {
                native.measurable && transform.pan_allowed(native.size, stage_viewport)
            });
        let panning = pannable && session.drag.is_some_and(|drag| drag.moved);
        let player_element = self.player_element();
        let center_surface = div()
            .id("media-viewer-center")
            .absolute()
            .left(layout.center.origin.x)
            .top(layout.center.origin.y)
            .w(layout.center.size.width)
            .h(layout.center.size.height)
            .overflow_hidden()
            .bg(theme.media_backdrop(backdrop))
            .when(pannable && !panning, |surface| surface.cursor_grab())
            .when(panning, |surface| surface.cursor_grabbing())
            .on_scroll(cx.listener(|this, event, window, cx| {
                this.on_center_scroll(event, window, cx);
            }))
            .on_pinch(cx.listener(|this, event, window, cx| {
                this.on_center_pinch(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.on_center_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event, window, cx| {
                this.on_center_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.on_center_up(event, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.on_center_up_out(event, window, cx);
                }),
            )
            .when_some(compare.clone(), |surface, pair| {
                let (before_presentation, after_presentation) =
                    compare_presentations.clone().unwrap_or((None, None));
                let Some(state) = self.compare_state.clone() else {
                    return surface;
                };
                surface.child(
                    CompareView::new("media-viewer-compare", pair.before, pair.after, state)
                        .mode(session.compare_mode)
                        .backdrop(backdrop)
                        .when_some(before_presentation.zip(after_presentation), |view, pair| {
                            view.presentations(pair.0, pair.1)
                        }),
                )
            })
            .when(compare.is_none(), |surface| {
                let fading = fade_previous.is_some();
                let surface = surface.when_some(fade_previous, |surface, previous| {
                    surface.child(self.sprite_element(
                        &previous,
                        center_relative,
                        aspect,
                        1. - fade_progress,
                    ))
                });
                let frame_opacity = frame_opacity * if fading { fade_progress } else { 1. };
                match player_element {
                    Some(player) => surface.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .opacity(frame_opacity)
                            .child(player),
                    ),
                    None => surface.child(
                        div()
                            .absolute()
                            .left(center_relative.origin.x)
                            .top(center_relative.origin.y)
                            .w(center_relative.size.width)
                            .h(center_relative.size.height)
                            .opacity(frame_opacity)
                            .child(
                                MediaFrame::new(
                                    ElementId::NamedChild(
                                        Arc::new(item.id().clone()),
                                        "viewer".into(),
                                    ),
                                    item.source().clone(),
                                )
                                .asset_type(item.asset_type())
                                .fit(MediaFit::Contain)
                                .viewer(true)
                                .backdrop(backdrop)
                                .when_some(presentation.clone(), |frame, presentation| {
                                    frame.presentation(presentation.instant())
                                })
                                .paint_size(Some(center_relative.size)),
                            ),
                    ),
                }
            });

        let alert = session.reveal_error.clone().map(|code| {
            InlineAlert::new(
                "media-viewer-reveal-error",
                t!("media.viewer.reveal_failed").into_owned(),
            )
            .tone(StatusTone::Danger)
            .detail(code)
            .into_any_element()
        });

        let strip = layout.filmstrip.map(|strip_bounds| {
            let gap = theme.style.space.control_gap;
            let sizes = strip_widths(&session.items, gap);
            let entity = cx.entity();
            let strip_opacity = chrome_opacity;
            let observe = weak.clone();
            div()
                .absolute()
                .left(strip_bounds.origin.x)
                .top(strip_bounds.origin.y)
                .w(strip_bounds.size.width)
                .h(strip_bounds.size.height)
                .overflow_hidden()
                .opacity(strip_opacity)
                .on_children_prepainted(move |bounds, window, cx| {
                    let Some(list) = bounds.first().copied() else {
                        return;
                    };
                    let observe = observe.clone();
                    window.defer(cx, move |window, cx| {
                        if let Err(error) = observe.update(cx, |viewer, cx| {
                            viewer.observe_strip(generation, list, window, cx);
                        }) {
                            logging::debug!(reason = %error, "media viewer strip measurement dropped");
                        }
                    });
                })
                .id("media-viewer-strip")
                .test_support()
                .on_hover(cx.listener(|this, hovered, window, cx| {
                    this.set_hover_region(HoverRegion::Filmstrip, *hovered, window, cx);
                }))
                .child(
                    h_virtual_list(
                        entity.clone(),
                        "media-viewer-filmstrip",
                        Rc::new(sizes),
                        move |viewer, range, window, cx| -> Vec<AnyElement> {
                            let Some(session) = viewer.session.as_ref() else {
                                return Vec::new();
                            };
                            let Some(cache) = viewer.cache.as_ref() else {
                                return Vec::new();
                            };
                            let cache = cache.read(cx);
                            let theme = cx.global::<AppTheme>().clone();
                            let scale = window.scale_factor();
                            let interactive = session.chrome_visible;
                            let gap = theme.style.space.control_gap;
                            range
                                .filter_map(|index| {
                                    let item = session.items.get(index)?;
                                    let width = filmstrip_tile_width(item);
                                    let frame = GeometrySize {
                                        width: px(width),
                                        height: px(FILMSTRIP_FRAME_HEIGHT),
                                    };
                                    let presentation = cache.presentation(&request_for(
                                        item,
                                        frame,
                                        scale,
                                        DecodeTier::Thumbnail,
                                    ));
                                    let current = index == session.index;
                                    let weak = entity.downgrade();
                                    let item_id = item.id().clone();
                                    let click_id = item_id.clone();
                                    Some(
                                        div()
                                            .id(ElementId::NamedChild(
                                                Arc::new(item_id.clone()),
                                                "filmstrip".into(),
                                            ))
                                            .w(px(width + gap.as_f32()))
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .when(interactive, |entry| {
                                                entry.on_click(move |_, window, cx| {
                                                    if let Err(error) = weak.update(cx, |viewer, cx| {
                                                        viewer.navigate_to_index_in_viewport(
                                                            &click_id, window, cx,
                                                        );
                                                    }) {
                                                        logging::debug!(reason = %error, "media viewer filmstrip click dropped");
                                                    }
                                                })
                                            })
                                            .child(
                                                div()
                                                    .w(px(width))
                                                    .h(px(FILMSTRIP_FRAME_HEIGHT))
                                                    .p(px(2.))
                                                    .rounded(theme.style.radius.xs)
                                                    .border(px(2.))
                                                    .border_color(if current {
                                                        theme.colors.accent.default
                                                    } else {
                                                        theme.colors.surface.raised
                                                    })
                                                    .bg(theme.colors.surface.raised)
                                                    .child(
                                                        MediaFrame::new(
                                                            ElementId::NamedChild(
                                                                Arc::new(item_id),
                                                                "frame".into(),
                                                            ),
                                                            item.source().clone(),
                                                        )
                                                        .asset_type(item.asset_type())
                                                        .fit(MediaFit::Contain)
                                                        .filmstrip(true)
                                                        .presentation(presentation.instant())
                                                            .paint_size(Some(GeometrySize {
                                                                width: px((width - 8.).max(1.)),
                                                                height: px(FILMSTRIP_FRAME_HEIGHT - 8.),
                                                            })),
                                                        ),
                                                )
                                                .into_any_element(),
                                    )
                                })
                                .collect()
                        },
                    )
                    .track_scroll(&self.filmstrip_scroll)
                    .w(strip_bounds.size.width),
                )
        });

        let info = layout.info.map(|info_bounds| {
            let entry = self.merged_item(&item, presentation.as_ref());
            div()
                .id("media-viewer-info-pane")
                .test_support()
                .absolute()
                .left(info_bounds.origin.x)
                .top(info_bounds.origin.y)
                .w(info_bounds.size.width)
                .h(info_bounds.size.height)
                .p(theme.style.space.panel_padding)
                .bg(theme.colors.surface.panel)
                .shadow(theme.shadow(theme::Elevation::Panel))
                .border_l(theme.style.border.width)
                .border_color(theme.colors.border.default)
                .on_mouse_move(cx.listener(|this, _event, window, cx| {
                    this.reveal_chrome(window, cx);
                }))
                .child(
                    ScrollRegion::new("media-viewer-info-scroll").child(
                        MediaInfo::new(entry)
                            .expanded(session.info_expanded)
                            .on_change(cx.listener(|this, expanded, _window, cx| {
                                if let Some(session) = this.session.as_mut() {
                                    session.info_expanded = *expanded;
                                }
                                cx.notify();
                            })),
                    ),
                )
        });

        let sprite_element = match (sprite, sprite_bounds) {
            (Some(sprite), Some(bounds)) => Some(self.sprite_element(&sprite, bounds, aspect, 1.)),
            _ => None,
        };

        let root_opacity = if phase == ViewerPhase::Closing && !reverse {
            close_fade
        } else {
            open_fade
        };
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .opacity(root_opacity)
            .on_children_prepainted(move |_, window, cx| {
                let viewport = window.viewport_size();
                let observer = weak.clone();
                window.defer(cx, move |window, cx| {
                    if resized
                        && let Err(error) = observer.update(cx, |viewer, cx| {
                            viewer.observe_viewport(generation, viewport, window, cx);
                        })
                    {
                        logging::debug!(
                            reason = %error,
                            "media viewer viewport observation dropped"
                        );
                    }
                });
                if let Some((expected, next)) = commit {
                    let updater = weak.clone();
                    window.defer(cx, move |window, cx| {
                        let applied = if finish {
                            updater.update(cx, |viewer, cx| {
                                viewer.finish_close_for(generation, window, cx)
                            })
                        } else {
                            updater.update(cx, |viewer, cx| {
                                viewer.advance_phase(generation, expected, next, window, cx);
                            })
                        };
                        if let Err(error) = applied {
                            logging::debug!(reason = %error, "media viewer phase commit dropped");
                        }
                    });
                }
            })
            .id("media-viewer")
            .track_focus(&self.focus)
            .role(Role::Dialog)
            .aria_label(title)
            .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
            .occlude()
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.on_key_down(event, window, cx);
            }))
            .map(|root| {
                let opacity = if phase == ViewerPhase::OpenPriming {
                    0.
                } else {
                    backdrop_opacity
                };
                if !in_dialog {
                    return root.child(self.backdrop_layer(&theme, backdrop, opacity));
                }
                root.child(
                    div()
                        .id("media-viewer-scrim")
                        .absolute()
                        .inset_0()
                        .bg(theme.colors.surface.scrim)
                        .opacity(opacity)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.request_close(window, cx)),
                        ),
                )
                .child(
                    div()
                        .id("media-viewer-panel")
                        .test_support()
                        .absolute()
                        .left(layout.panel.origin.x)
                        .top(layout.panel.origin.y)
                        .w(layout.panel.size.width)
                        .h(layout.panel.size.height)
                        .occlude()
                        .bg(theme.colors.surface.raised)
                        .border(theme.style.border.width)
                        .border_color(theme.colors.border.default)
                        .rounded(theme.style.radius.overlay)
                        .shadow(theme.floating_shadow(theme::Elevation::Overlay)),
                )
            })
            .children(sprite_element)
            .child(top_band)
            .child(center_surface)
            .children(nav_visible.then_some(prev))
            .children(nav_visible.then_some(next))
            .children(strip)
            .children(info)
            .when_some(alert, |root, alert| {
                let padding = theme.style.space.panel_padding;
                root.child(
                    div()
                        .absolute()
                        .left(layout.stage.origin.x + padding)
                        .top(layout.stage.origin.y + theme.style.space.control_gap)
                        .w((layout.stage.size.width - padding * 2.).max(px(0.)))
                        .child(alert),
                )
            })
            .focus_trap("media-viewer-focus-trap", &self.focus)
            .into_any_element()
    }
}

impl MediaViewer {
    fn navigate_to_index_in_viewport(
        &mut self,
        id: &ElementId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .session
            .as_ref()
            .and_then(|session| session.items.iter().position(|item| item.id() == id));
        if let Some(index) = index {
            self.navigate_to_index(index, window, cx);
        }
    }

    fn compare_presentations(
        &self,
        pair: &ComparePair,
        layout: &ViewerLayout,
        mode: CompareMode,
        scale: f32,
        cx: &App,
    ) -> (Option<ThumbnailPresentation>, Option<ThumbnailPresentation>) {
        let Some(cache) = self.cache.as_ref() else {
            return (None, None);
        };
        let cache = cache.read(cx);
        let gap = cx.global::<AppTheme>().style.space.control_gap;
        let width = match mode {
            CompareMode::SideBySide => {
                ((layout.center.size.width.as_f32() - gap.as_f32()) / 2.).max(1.)
            }
            CompareMode::Slider => layout.center.size.width.as_f32().max(1.),
        };
        let plane = GeometrySize {
            width: px(width),
            height: layout.center.size.height,
        };
        (
            Some(cache.presentation(&request_for(&pair.before, plane, scale, DecodeTier::Viewer))),
            Some(cache.presentation(&request_for(&pair.after, plane, scale, DecodeTier::Viewer))),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use app::playback::PlaybackStatus;

    use super::super::frame::{MediaMetadata, MediaSource, MediaState};
    use super::super::playback::{PlaybackKind, test_support};
    use super::*;
    use gpui::TestAppContext;
    use gpui::test::TestWindowExt as _;
    use gpui::{Modifiers, point, size};
    use theme::{ThemePreference, ThemeRegistry};

    fn install_theme(cx: &mut App) {
        gpui::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn extent(width: f32, height: f32) -> GeometrySize<f32> {
        GeometrySize { width, height }
    }

    fn position(x: f32, y: f32) -> Point<f32> {
        Point { x, y }
    }

    fn image_item(id: &'static str) -> MediaItem {
        MediaItem::new(
            id,
            id,
            AssetType::Image,
            MediaSource::Placeholder(MediaState::Loading),
        )
    }

    fn video_item(id: &'static str) -> MediaItem {
        MediaItem::new(
            id,
            id,
            AssetType::Video,
            MediaSource::Placeholder(MediaState::Loading),
        )
    }

    fn displayed_pixels(native: GeometrySize<f32>, zoom: f32, scale: f32) -> GeometrySize<f32> {
        GeometrySize {
            width: native.width * zoom * scale,
            height: native.height * zoom * scale,
        }
    }

    #[test]
    fn manual_zoom_clamps_and_fit_can_be_smaller() {
        let huge = extent(20_000., 10_000.);
        let viewport = extent(1000., 600.);
        let fit = fit_zoom(huge, viewport).expect("fit");
        assert!(fit < MIN_ZOOM);
        let small = extent(200., 100.);
        let small_fit = fit_zoom(small, viewport).expect("fit");
        assert_eq!(small_fit, 1.);
        let mut transform = ViewerTransform::fit();
        transform.zoom_by(100., Point::default(), small, viewport);
        assert_eq!(transform.zoom, Zoom::Manual(MAX_ZOOM));
        transform.zoom_by(0.00001, Point::default(), small, viewport);
        assert_eq!(transform.zoom, Zoom::Manual(MIN_ZOOM));
        let before = transform;
        assert!(!transform.zoom_by(f32::NAN, Point::default(), small, viewport));
        assert_eq!(transform, before);
        assert!(clamp_manual(f32::NAN).is_none());
        assert!(clamp_manual(-1.).is_none());
        assert_eq!(clamp_manual(0.1), Some(MIN_ZOOM));
        assert_eq!(clamp_manual(100.), Some(MAX_ZOOM));
    }

    #[test]
    fn pointer_anchor_keeps_image_coordinate() {
        let native = extent(2000., 1000.);
        let viewport = extent(1000., 1000.);
        let mut transform = ViewerTransform::fit();
        transform.zoom_by(1., Point::default(), native, viewport);
        let anchor = position(120., -40.);
        let (displayed, zoom) = transform.displayed(native, viewport).expect("displayed");
        let point_before = image_coordinate(transform.center, displayed, anchor);
        assert!(transform.zoom_by(2., anchor, native, viewport));
        let (displayed_after, zoom_after) =
            transform.displayed(native, viewport).expect("displayed");
        let point_after = image_coordinate(transform.center, displayed_after, anchor);
        assert!((point_before.x - point_after.x).abs() < 1e-3);
        assert!((point_before.y - point_after.y).abs() < 1e-3);
        assert!(zoom_after > zoom);
        let finite = transform.zoom_by(1.5, anchor, extent(0., 0.), viewport);
        assert!(!finite);
        assert!(transform.center.x.is_finite() && transform.center.y.is_finite());
    }

    #[test]
    fn pan_allows_image_edge_to_touch_viewport_center() {
        let viewport = extent(1000., 800.);
        for native in [extent(200., 100.), extent(4000., 3000.)] {
            let mut transform = ViewerTransform::fit();
            transform.zoom_by(2., Point::default(), native, viewport);
            let (displayed, _) = transform.displayed(native, viewport).expect("displayed");
            assert!(transform.pan_by(position(100_000., 100_000.), native, viewport));
            assert_eq!(transform.center.x, displayed.width / 2.);
            assert_eq!(transform.center.y, displayed.height / 2.);
            assert!(transform.pan_by(position(-200_000., -200_000.), native, viewport));
            assert_eq!(transform.center.x, -displayed.width / 2.);
            assert_eq!(transform.center.y, -displayed.height / 2.);
        }
    }

    #[test]
    fn unmodified_wheel_pans_only_when_zoomed_in() {
        let native = extent(2000., 1000.);
        let viewport = extent(1000., 1000.);
        let fit = fit_zoom(native, viewport).expect("fit");
        let delta = position(10., 30.);
        let fit_transform = ViewerTransform::fit();
        assert_eq!(
            wheel_action(
                &fit_transform,
                WheelInput {
                    delta,
                    zoom_modifier: false,
                    modified: false,
                    line_height: 20.,
                    pointer: Point::default(),
                },
                native,
                viewport
            ),
            WheelAction::Ignore
        );
        let manual_fit = ViewerTransform {
            zoom: Zoom::Manual(fit),
            center: Point::default(),
        };
        assert_eq!(
            wheel_action(
                &manual_fit,
                WheelInput {
                    delta,
                    zoom_modifier: false,
                    modified: false,
                    line_height: 20.,
                    pointer: Point::default(),
                },
                native,
                viewport
            ),
            WheelAction::Ignore
        );
        let zoomed = ViewerTransform {
            zoom: Zoom::Manual(fit * 2.),
            center: Point::default(),
        };
        assert_eq!(
            wheel_action(
                &zoomed,
                WheelInput {
                    delta,
                    zoom_modifier: false,
                    modified: false,
                    line_height: 20.,
                    pointer: Point::default(),
                },
                native,
                viewport
            ),
            WheelAction::Pan(position(-10., -30.))
        );
        assert!(matches!(
            wheel_action(
                &zoomed,
                WheelInput {
                    delta,
                    zoom_modifier: true,
                    modified: true,
                    line_height: 20.,
                    pointer: Point::default(),
                },
                native,
                viewport
            ),
            WheelAction::Zoom { factor, .. } if factor > 1.
        ));
        assert_eq!(
            wheel_action(
                &zoomed,
                WheelInput {
                    delta,
                    zoom_modifier: false,
                    modified: true,
                    line_height: 20.,
                    pointer: Point::default(),
                },
                native,
                viewport
            ),
            WheelAction::Ignore
        );
    }

    #[test]
    fn double_click_toggles_fit_and_native() {
        let scale = 2.;
        let native = extent(2000., 1000.);
        let viewport = extent(1000., 600.);
        let mut transform = ViewerTransform::fit();
        let anchor = position(80., -20.);
        let (fitted, _) = transform.displayed(native, viewport).expect("displayed");
        let point_before = image_coordinate(transform.center, fitted, anchor);
        assert!(transform.toggle_native(anchor, native, viewport, true));
        let (displayed, zoom) = transform.displayed(native, viewport).expect("displayed");
        assert!((zoom - 1.).abs() < 1e-6);
        let point_after = image_coordinate(transform.center, displayed, anchor);
        assert!((point_before.x - point_after.x).abs() < 1e-3);
        assert!((point_before.y - point_after.y).abs() < 1e-3);
        let destination = displayed_pixels(native, zoom, scale);
        assert!((destination.width - native.width * scale).abs() < 1e-3);
        assert!((destination.height - native.height * scale).abs() < 1e-3);
        assert!(transform.toggle_native(anchor, native, viewport, true));
        assert_eq!(transform, ViewerTransform::fit());
        assert_eq!(transform.center, Point::default());
        assert!(!transform.toggle_native(anchor, native, viewport, false));
    }

    #[test]
    fn navigation_stops_at_ends_and_resets_transform() {
        assert_eq!(clamp_index(0, 0), None);
        assert_eq!(clamp_index(10, 4), Some(3));
        assert_eq!(target_index(0, 0, 1), None);
        assert_eq!(target_index(1, 0, 1), None);
        assert_eq!(target_index(4, 0, -1), None);
        assert_eq!(target_index(4, 3, 1), None);
        assert_eq!(target_index(4, 1, 1), Some(2));
        assert_eq!(compare_pair_indices(1, 0), None);
        assert_eq!(compare_pair_indices(4, 2), Some((2, 3)));
        assert_eq!(compare_pair_indices(4, 3), Some((3, 2)));
        let transform = ViewerTransform::fit();
        assert_eq!(transform, ViewerTransform::fit());
        assert_eq!(transform.center, Point::default());
    }

    #[test]
    fn viewer_interest_follows_current_pair_and_filmstrip() {
        let no_strip = single_interest(24, 10, None);
        assert_eq!(no_strip.visible, vec![10, 9, 11]);
        assert!(no_strip.prefetch.is_empty());
        let with_strip = single_interest(24, 10, Some(8..13));
        assert_eq!(with_strip.visible, vec![10, 9, 11]);
        assert_eq!(with_strip.prefetch, vec![8, 12]);
        let compare = compare_interest(3, 4);
        assert_eq!(compare.visible, vec![3, 4]);
        assert_eq!(compare.visible.len(), 2);
        assert!(compare.prefetch.is_empty());
        assert_eq!(single_interest(0, 0, None), InterestPlan::default());
        assert_eq!(single_interest(24, 0, None).visible, vec![0, 1]);
        assert_eq!(single_interest(24, 23, None).visible, vec![23, 22]);
        assert_eq!(strip_range(&[56.; 12], 200., 0.), 0..8);
        assert_eq!(strip_range(&[56.; 12], 0., 0.), 0..0);
        assert_eq!(strip_range(&[], 200., 0.), 0..0);
        assert_eq!(strip_range(&[100.; 4], 100., 400.), 3..4);
    }

    #[test]
    fn shared_origin_requires_a_nonempty_rectangle_inside_the_viewport() {
        let viewport = Bounds::from_corners(Point::default(), point(px(300.), px(200.)));
        let inside = Bounds::from_corners(point(px(200.), px(100.)), viewport.bottom_right());
        let clipped = Bounds::from_corners(point(px(200.), px(100.)), point(px(301.), px(200.)));
        let outside = Bounds::from_corners(point(px(-50.), px(20.)), point(px(-10.), px(80.)));
        assert!(visible_origin(inside, viewport));
        assert!(!visible_origin(clipped, viewport));
        assert!(!visible_origin(outside, viewport));
        assert!(!visible_origin(Bounds::default(), viewport));
    }

    #[test]
    fn reversed_transition_requires_current_visible_origin() {
        let allowed = ReverseCheck {
            item_unchanged: true,
            origin_visible: true,
            raster_available: true,
            single_mode: true,
            raster_intersects: true,
        };
        assert!(reversed_transition_allowed(allowed));
        assert!(!reversed_transition_allowed(ReverseCheck {
            item_unchanged: false,
            ..allowed
        }));
        assert!(!reversed_transition_allowed(ReverseCheck {
            origin_visible: false,
            ..allowed
        }));
        assert!(!reversed_transition_allowed(ReverseCheck {
            raster_available: false,
            ..allowed
        }));
        assert!(!reversed_transition_allowed(ReverseCheck {
            single_mode: false,
            ..allowed
        }));
        assert!(!reversed_transition_allowed(ReverseCheck {
            raster_intersects: false,
            ..allowed
        }));
    }

    #[test]
    fn chrome_timeout_hides_only_an_idle_open_viewer() {
        assert!(chrome_should_hide(true, true, true, false, false, false));
        assert!(!chrome_should_hide(false, true, true, false, false, false));
        assert!(!chrome_should_hide(true, false, true, false, false, false));
        assert!(!chrome_should_hide(true, true, false, false, false, false));
        assert!(!chrome_should_hide(true, true, true, true, false, false));
        assert!(!chrome_should_hide(true, true, true, false, true, false));
        assert!(!chrome_should_hide(true, true, true, false, false, true));
    }

    fn image_coordinate(
        center: Point<f32>,
        displayed: GeometrySize<f32>,
        offset: Point<f32>,
    ) -> Point<f32> {
        Point {
            x: (offset.x - (center.x - displayed.width / 2.)) / displayed.width,
            y: (offset.y - (center.y - displayed.height / 2.)) / displayed.height,
        }
    }

    #[test]
    fn info_is_merged_with_cached_metadata() {
        let item = image_item("merged");
        assert!(item.metadata_ref().image.is_none());
        let merged = merge_info_item(&item, None);
        assert!(merged.metadata_ref().image.is_none());
    }

    fn playback_item(id: &'static str, label: &'static str, asset_type: AssetType) -> MediaItem {
        MediaItem::new(
            id,
            label,
            asset_type,
            MediaSource::LocalFile(std::path::PathBuf::from(format!("/media/{id}.bin"))),
        )
    }

    fn settle_open(window: &mut gpui::VisualTestContext) {
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(600));
            window.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn viewer_plays_audio_and_video_and_releases_its_source(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (runtime, fake) = cx.update(test_support::install);
        let (_, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            viewer.start_for_test(
                vec![
                    playback_item("viewer-video", "clip.webm", AssetType::Video),
                    playback_item("viewer-audio", "voice.wav", AssetType::Audio),
                ],
                0,
                None,
                window,
                cx,
            );
            viewer
        });
        settle_open(window);
        let video = window
            .update(|_, cx| runtime.read(cx).current().map(|session| session.id()))
            .expect("video session");
        fake.complete_open(video, Ok(test_support::metadata(Some(Duration::new(4, 0)))));
        window.run_until_parked();
        let playing = window
            .update(|_, cx| {
                runtime
                    .read(cx)
                    .current()
                    .map(|session| session.snapshot().clone())
            })
            .expect("video snapshot");
        assert_eq!(playing.status, PlaybackStatus::Playing);
        assert!(playing.muted);

        window.update(|window, cx| window.press("right", cx));
        window.run_until_parked();
        assert!(
            window.update(|_, cx| runtime.read(cx).session(video).is_none()),
            "navigating away releases the previous source"
        );
        let audio = window
            .update(|_, cx| {
                runtime
                    .read(cx)
                    .current()
                    .map(|session| (session.id(), session.kind()))
            })
            .expect("audio session");
        assert_eq!(audio.1, PlaybackKind::Audio);
        fake.complete_open(
            audio.0,
            Ok(test_support::audio_metadata(Some(Duration::new(60, 0)))),
        );
        window.run_until_parked();
        let audio_status = window
            .update(|_, cx| {
                runtime
                    .read(cx)
                    .current()
                    .map(|session| session.snapshot().status)
            })
            .expect("audio snapshot");
        assert_eq!(audio_status, PlaybackStatus::Ready);

        window.update(|window, cx| window.press("escape", cx));
        window.run_until_parked();
        assert!(
            window.update(|_, cx| runtime.read(cx).current().is_none()),
            "closing the viewer releases the audio source"
        );
    }

    #[gpui_kit::test]
    fn viewer_close_restores_source_focus_or_reveals_virtual_row(cx: &mut TestAppContext) {
        cx.update(install_theme);
        cx.update(|cx| cx.set_reduce_motion(true));
        let restored = Rc::new(Cell::new(0));
        let source = cx.update(|cx| cx.focus_handle());
        let (_, window) = cx.add_window_view({
            let restored = restored.clone();
            let source = source.clone();
            move |window, cx: &mut Context<MediaViewer>| {
                let source_for_restore = source.clone();
                let mut viewer = MediaViewer::new(window, cx);
                let origin = ViewerOrigin::new(
                    ElementId::Name("viewer-source".into()),
                    Bounds::new(
                        Point {
                            x: px(16.),
                            y: px(16.),
                        },
                        GeometrySize {
                            width: px(120.),
                            height: px(90.),
                        },
                    ),
                    source,
                )
                .on_restore_focus(move |window, cx| {
                    restored.set(restored.get() + 1);
                    source_for_restore.focus(window, cx);
                });
                viewer.start_for_test(
                    vec![image_item("viewer-source")],
                    0,
                    Some(origin),
                    window,
                    cx,
                );
                viewer
            }
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(600));
            window.run_until_parked();
        }
        window.update(|window, cx| window.press("escape", cx));
        window.run_until_parked();
        for _ in 0..6 {
            window.update(|window, cx| window.render_frame(cx));
            window
                .background_executor
                .advance_clock(Duration::from_millis(600));
            window.run_until_parked();
        }
        assert_eq!(restored.get(), 1);
    }

    #[gpui_kit::test]
    fn chrome_timeout_stops_after_hiding(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let (viewer, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            viewer.start_for_test(vec![image_item("chrome")], 0, None, window, cx);
            viewer
        });
        for _ in 0..8 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(100));
            window.run_until_parked();
        }
        let visible = || {
            app.update(|cx| {
                viewer
                    .read(cx)
                    .session
                    .as_ref()
                    .is_some_and(|session| session.chrome_visible)
            })
        };
        assert!(visible());
        window.update(|window, cx| {
            window.simulate_mouse_move(point(px(640.), px(400.)), cx);
            window.render_frame(cx);
        });
        app.run_until_parked();
        window
            .background_executor
            .advance_clock(Duration::from_millis(3000));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert!(!visible());
        window.update(|window, cx| window.press("i", cx));
        assert!(visible());
    }

    #[gpui_kit::test]
    fn filmstrip_hover_rearms_chrome_timeout_when_filmstrip_disappears(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let (viewer, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            viewer.start_for_test(
                vec![
                    sized_image_item("hover-strip-a"),
                    sized_image_item("hover-strip-b"),
                ],
                0,
                None,
                window,
                cx,
            );
            viewer
        });
        window.simulate_resize(size(px(1600.), px(900.)));
        for _ in 0..8 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(100));
            window.run_until_parked();
        }
        let visible = || {
            app.update(|cx| {
                viewer
                    .read(cx)
                    .session
                    .as_ref()
                    .is_some_and(|session| session.chrome_visible)
            })
        };
        assert!(visible());
        window.update(|window, cx| {
            assert!(window.try_find("media-viewer-strip").is_some());
            window.hover("media-viewer-strip", cx);
        });
        assert!(app.update(|cx| viewer.read(cx).chrome_hovered()));
        assert!(visible());
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.enter_compare(window, cx));
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert!(window.update(|window, _| window.try_find("media-viewer-strip").is_none()));
        assert!(app.update(|cx| !viewer.read(cx).chrome_hovered()));
        assert!(visible());
        window
            .background_executor
            .advance_clock(Duration::from_millis(3000));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert!(!visible());
    }

    #[gpui_kit::test]
    fn hover_regions_accept_region_moves_in_either_event_order(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let (viewer, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            viewer.start_for_test(
                vec![image_item("hover-order-a"), image_item("hover-order-b")],
                0,
                None,
                window,
                cx,
            );
            viewer
        });
        for _ in 0..8 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(100));
            window.run_until_parked();
        }
        for (from, to) in [
            (HoverRegion::TopBand, HoverRegion::Previous),
            (HoverRegion::Previous, HoverRegion::Next),
        ] {
            for events in [[(from, false), (to, true)], [(to, true), (from, false)]] {
                window.update(|window, cx| {
                    viewer.update(cx, |viewer, cx| {
                        viewer.hover = HoverRegions::default();
                        viewer.set_hover_region(from, true, window, cx);
                        for (region, hovered) in events {
                            viewer.set_hover_region(region, hovered, window, cx);
                        }
                        assert!(viewer.chrome_hovered());
                        assert!(viewer.nav_hovered());
                        viewer.set_hover_region(to, true, window, cx);
                        assert!(viewer.chrome_hovered());
                        assert!(viewer.nav_hovered());
                        viewer.set_hover_region(to, false, window, cx);
                    });
                });
                assert!(app.update(|cx| {
                    let viewer = viewer.read(cx);
                    !viewer.chrome_hovered() && !viewer.nav_hovered()
                }));
            }
        }
    }

    struct ViewerBackground {
        clicks: Rc<Cell<usize>>,
    }

    impl Render for ViewerBackground {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            div()
                .id("viewer-background")
                .test_support()
                .size_full()
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
        }
    }

    fn localized_label(label: Option<&str>, en: &str, zh: &str) -> bool {
        label == Some(en) || label == Some(zh)
    }

    #[gpui_kit::test]
    fn viewer_blocks_background_pointer_until_closed(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let restored = Rc::new(Cell::new(0));
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
            MediaViewer::register(cx);
        });
        let source = cx.update(|cx| cx.focus_handle());
        let (root, window) = {
            let clicks = clicks.clone();
            cx.add_window_view(move |window, cx| {
                let background = cx.new(|_| ViewerBackground { clicks });
                Root::new(background, window, cx)
            })
        };
        let viewer = window.update(|_, cx| {
            root.read(cx)
                .plugin::<MediaViewer>()
                .expect("media viewer plugin")
        });
        let source_for_restore = source.clone();
        let restored_for_restore = restored.clone();
        let origin = ViewerOrigin::new(
            ElementId::Name("viewer-background".into()),
            Bounds::new(
                Point {
                    x: px(0.),
                    y: px(0.),
                },
                GeometrySize {
                    width: px(48.),
                    height: px(48.),
                },
            ),
            source,
        )
        .on_restore_focus(move |window, cx| {
            restored_for_restore.set(restored_for_restore.get() + 1);
            source_for_restore.focus(window, cx);
        });
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test(
                    vec![image_item("viewer-background")],
                    0,
                    Some(origin),
                    window,
                    cx,
                );
            });
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
        let center = window
            .update(|window, _| window.find("viewer-background"))
            .bounds()
            .center();
        window.simulate_click(center, Modifiers::default());
        assert_eq!(clicks.get(), 0);
        window.update(|window, cx| window.click("media-viewer-close", cx));
        for _ in 0..6 {
            window.update(|window, cx| window.render_frame(cx));
            window
                .background_executor
                .advance_clock(Duration::from_millis(200));
            window.run_until_parked();
        }
        assert!(
            window.update(|_, cx| viewer.read(cx).session.is_none()),
            "viewer did not close"
        );
        assert_eq!(restored.get(), 1);
        window.simulate_click(center, Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }

    #[gpui_kit::test]
    fn viewer_navigation_disables_at_ends_with_reason(cx: &mut TestAppContext) {
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
            MediaViewer::register(cx);
        });
        let (root, window) = cx.add_window_view(|window, cx| {
            let background = cx.new(|_| ViewerBackground {
                clicks: Rc::new(Cell::new(0)),
            });
            Root::new(background, window, cx)
        });
        let viewer = window.update(|_, cx| {
            root.read(cx)
                .plugin::<MediaViewer>()
                .expect("media viewer plugin")
        });
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test(
                    vec![
                        image_item("viewer-first"),
                        image_item("viewer-second"),
                        image_item("viewer-third"),
                    ],
                    0,
                    None,
                    window,
                    cx,
                );
            });
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
        let prev = window.update(|window, _| window.find("media-viewer-prev"));
        assert_eq!(prev.disabled(), Some(true));
        assert!(localized_label(
            prev.label(),
            "This is the first item",
            "已是第一项"
        ));
        assert!(
            window
                .update(|window, _| window.try_find("media-viewer-prev-tooltip"))
                .is_some()
        );
        let next = window.update(|window, _| window.find("media-viewer-next"));
        assert!(localized_label(next.label(), "Next item", "下一项"));
        assert_ne!(next.disabled(), Some(true));
        let queue_prev = window.update(|window, _| window.find("media-viewer-queue-prev"));
        assert_eq!(queue_prev.disabled(), Some(true));
        assert!(localized_label(
            queue_prev.label(),
            "This is the first item",
            "已是第一项"
        ));
        let queue_next = window.update(|window, _| window.find("media-viewer-queue-next"));
        assert_ne!(queue_next.disabled(), Some(true));
        assert!(localized_label(queue_next.label(), "Next item", "下一项"));
        window.update(|window, cx| {
            window.hover("media-viewer-prev-tooltip", cx);
            window.click("media-viewer-prev", cx);
        });
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|_, cx| viewer
                .read(cx)
                .session
                .as_ref()
                .map(|session| session.index)),
            Some(0)
        );
        window.update(|window, cx| window.hover("media-viewer-next-tooltip", cx));
        for _ in 0..2 {
            window.update(|window, cx| window.click("media-viewer-next", cx));
            window.update(|window, cx| window.render_frame(cx));
        }
        assert_eq!(
            window.update(|_, cx| viewer
                .read(cx)
                .session
                .as_ref()
                .map(|session| session.index)),
            Some(2)
        );
        let next = window.update(|window, _| window.find("media-viewer-next"));
        assert_eq!(next.disabled(), Some(true));
        assert!(localized_label(
            next.label(),
            "This is the last item",
            "已是最后一项"
        ));
        let prev = window.update(|window, _| window.find("media-viewer-prev"));
        assert!(localized_label(prev.label(), "Previous item", "上一项"));
        assert_ne!(prev.disabled(), Some(true));
        let queue_prev = window.update(|window, _| window.find("media-viewer-queue-prev"));
        assert_ne!(queue_prev.disabled(), Some(true));
        let queue_next = window.update(|window, _| window.find("media-viewer-queue-next"));
        assert_eq!(queue_next.disabled(), Some(true));
        assert!(localized_label(
            queue_next.label(),
            "This is the last item",
            "已是最后一项"
        ));
        window.update(|window, cx| window.click("media-viewer-next", cx));
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|_, cx| viewer
                .read(cx)
                .session
                .as_ref()
                .map(|session| session.index)),
            Some(2)
        );
    }

    #[test]
    fn filmstrip_is_only_mounted_for_wide_regular_windows() {
        let size = |width: f32, height: f32| GeometrySize {
            width: px(width),
            height: px(height),
        };
        assert!(filmstrip_allowed_for(size(1600., 900.), false));
        assert!(filmstrip_allowed_for(size(2400., 1000.), false));
        assert!(!filmstrip_allowed_for(size(1280., 800.), false));
        assert!(!filmstrip_allowed_for(size(1599., 900.), false));
        assert!(!filmstrip_allowed_for(size(1600., 700.), false));
        assert!(!filmstrip_allowed_for(size(1600., 900.), true));
        let wide = layout_for(size(1600., 900.), false, true, px(16.));
        assert_eq!(
            wide.filmstrip.map(|strip| strip.size.height),
            Some(px(FILMSTRIP_HEIGHT))
        );
    }

    #[test]
    fn info_docks_beside_the_stage_and_filmstrip() {
        for (width, height, strip) in [(1280., 800., true), (960., 700., false)] {
            let viewport = GeometrySize {
                width: px(width),
                height: px(height),
            };
            let layout = layout_for(viewport, true, strip, px(16.));
            let info = layout.info.expect("open info panel");
            assert_eq!(
                info.origin.x,
                layout.stage.origin.x + layout.stage.size.width
            );
            assert_eq!(info.origin.y, layout.stage.origin.y);
            assert_eq!(info.origin.x + info.size.width, viewport.width);
            assert_eq!(info.origin.y + info.size.height, viewport.height);
        }
    }

    #[test]
    fn stage_padding_is_uniform_around_the_media() {
        let viewport = GeometrySize {
            width: px(1280.),
            height: px(800.),
        };
        let inset = px(16.);
        let layout = layout_for(viewport, true, true, inset);
        assert_eq!(layout.stage.origin.x, px(0.));
        assert_eq!(layout.stage.origin.y, px(TOP_BAND_HEIGHT));
        assert_eq!(layout.center.origin.x, layout.stage.origin.x + inset);
        assert_eq!(layout.center.origin.y, layout.stage.origin.y + inset);
        assert_eq!(
            layout.stage.size.width - layout.center.size.width,
            inset * 2.
        );
        assert_eq!(
            layout.stage.size.height - layout.center.size.height,
            inset * 2.
        );
        assert!(layout.center.size.width > px(0.));
        assert!(layout.center.size.height > px(0.));
        let tiny = layout_for(
            GeometrySize {
                width: px(20.),
                height: px(20.),
            },
            false,
            false,
            inset,
        );
        assert_eq!(tiny.center.size.width, px(0.));
        assert_eq!(tiny.center.size.height, px(0.));
    }

    #[test]
    fn compare_queue_navigation_stops_before_the_last_partner() {
        assert_eq!(compare_queue_bounds(0, 0), (false, false));
        assert_eq!(compare_queue_bounds(1, 0), (false, false));
        assert_eq!(compare_queue_bounds(2, 0), (false, false));
        assert_eq!(compare_queue_bounds(3, 0), (false, true));
        assert_eq!(compare_queue_bounds(3, 1), (true, false));
        assert_eq!(compare_queue_bounds(4, 1), (true, true));
        assert_eq!(compare_queue_bounds(4, 2), (true, false));
        assert_eq!(compare_queue_bounds(4, 3), (true, false));
    }

    #[test]
    fn compare_queue_navigation_never_wraps_from_the_last_item() {
        assert_eq!(compare_navigate_target(0, 0, 1), None);
        assert_eq!(compare_navigate_target(1, 0, -1), None);
        assert_eq!(compare_navigate_target(2, 0, 1), None);
        assert_eq!(compare_navigate_target(2, 1, -1), None);
        assert_eq!(compare_navigate_target(5, 0, 1), Some(1));
        assert_eq!(compare_navigate_target(5, 2, 1), Some(3));
        assert_eq!(compare_navigate_target(5, 3, 1), None);
        assert_eq!(compare_navigate_target(5, 4, 1), None);
        assert_eq!(compare_navigate_target(5, 4, -1), Some(2));
        assert_eq!(compare_navigate_target(5, 1, -1), Some(0));
        assert_eq!(compare_navigate_target(5, 0, -1), None);
        assert_eq!(compare_navigate_target(5, 3, 0), None);
    }

    #[test]
    fn compare_queue_steps_stop_at_non_image_pairs() {
        let images_then_video = vec![
            image_item("a"),
            image_item("b"),
            image_item("c"),
            video_item("d"),
        ];
        assert_eq!(compare_queue_steps(&images_then_video, 0), (false, true));
        assert_eq!(compare_queue_steps(&images_then_video, 1), (true, false));
        let image_video_image = vec![
            image_item("a"),
            video_item("b"),
            image_item("c"),
            image_item("d"),
        ];
        assert_eq!(compare_queue_steps(&image_video_image, 0), (false, false));
        assert_eq!(compare_queue_steps(&image_video_image, 2), (false, false));
        assert_eq!(compare_queue_steps(&[image_item("a")], 0), (false, false));
        assert_eq!(
            compare_queue_steps(&[image_item("a"), image_item("b")], 0),
            (false, false)
        );
    }

    fn sized_image_item(id: &'static str) -> MediaItem {
        image_item(id).metadata(MediaMetadata::default().dimensions(1000, 500))
    }

    fn compare_zoom(
        window: &mut gpui::VisualTestContext,
        viewer: &Entity<MediaViewer>,
    ) -> Option<f32> {
        window.update(|_, cx| -> Option<f32> {
            viewer
                .read(cx)
                .compare_state
                .as_ref()?
                .read(cx)
                .zoom_level(true, extent(1000., 500.))
        })
    }

    #[gpui_kit::test]
    fn compare_mode_shares_viewer_zoom_and_reset(cx: &mut TestAppContext) {
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
            MediaViewer::register(cx);
        });
        let (root, window) = cx.add_window_view(|window, cx| {
            let background = cx.new(|_| ViewerBackground {
                clicks: Rc::new(Cell::new(0)),
            });
            Root::new(background, window, cx)
        });
        let viewer = window.update(|_, cx| {
            root.read(cx)
                .plugin::<MediaViewer>()
                .expect("media viewer plugin")
        });
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test(
                    vec![
                        sized_image_item("compare-first"),
                        sized_image_item("compare-second"),
                    ],
                    0,
                    None,
                    window,
                    cx,
                );
            });
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.enter_compare(window, cx));
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
        assert!(window.update(|_, cx| {
            viewer
                .read(cx)
                .session
                .as_ref()
                .is_some_and(|session| session.compare.is_some())
        }));
        assert!(
            window
                .update(|window, _| window.try_find("media-viewer-compare-sync"))
                .is_some()
        );
        assert!(window.update(|window, cx| viewer.read(cx).focus.contains_focused(window, cx)));
        let initial = compare_zoom(window, &viewer).expect("compare zoom");
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.adjust_zoom(1.25, window, cx));
        });
        assert!(compare_zoom(window, &viewer).expect("zoomed compare") > initial);
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.reset_zoom(window, cx));
        });
        assert!((compare_zoom(window, &viewer).expect("reset compare") - initial).abs() < 1e-4);
    }

    #[test]
    fn compare_sync_badge_copy_is_localized_in_both_locales() {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            crate::i18n::localize_key("media.viewer.compare_sync"),
            "Zoom & pan linked"
        );
        drop(english);
        let chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            crate::i18n::localize_key("media.viewer.compare_sync"),
            "缩放与平移已同步"
        );
        drop(chinese);
    }

    fn placeholder(width: u32, height: u32) -> ThumbnailPresentation {
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255])),
        )]));
        ThumbnailPresentation::extracted(image, width, height)
    }

    fn file_item(id: &'static str) -> MediaItem {
        MediaItem::new(
            id,
            id,
            AssetType::Image,
            MediaSource::LocalFile(std::path::PathBuf::from(format!("/missing/{id}.png"))),
        )
    }

    fn render_frames(window: &mut gpui::VisualTestContext) {
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(200));
            window.run_until_parked();
        }
    }

    fn session_mode(
        window: &mut gpui::VisualTestContext,
        viewer: &Entity<MediaViewer>,
    ) -> Option<MediaPreviewMode> {
        window.update(|_, cx| viewer.read(cx).session.as_ref().map(|session| session.mode))
    }

    #[test]
    fn dialog_wraps_the_media_and_stays_inside_the_window() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let native = |width: f32, height: f32| {
            Some(NativeExtent {
                size: extent(width, height),
                measurable: true,
            })
        };
        for viewport in [size(px(1280.), px(800.)), size(px(960.), px(700.))] {
            for (asset_type, native) in [
                (AssetType::Image, native(4000., 2250.)),
                (AssetType::Image, native(900., 4000.)),
                (AssetType::Image, native(80., 60.)),
                (AssetType::Image, None),
                (AssetType::Video, native(1080., 1920.)),
                (AssetType::Audio, None),
            ] {
                let layout = dialog_layout_for(viewport, asset_type, native, &theme);
                assert!(layout.panel.origin.x >= theme.style.layout.overlay_edge_margin);
                assert!(layout.panel.origin.y >= theme.style.layout.overlay_edge_margin);
                assert!(layout.panel.right() < viewport.width);
                assert!(layout.panel.bottom() < viewport.height);
                assert!(layout.center.size.width > px(0.));
                assert!(layout.center.size.height > px(0.));
                assert!(layout.filmstrip.is_none() && layout.info.is_none());
            }
        }
        let small = dialog_layout_for(
            size(px(1280.), px(800.)),
            AssetType::Image,
            native(640., 480.),
            &theme,
        );
        assert_eq!(small.center.size, size(px(640.), px(480.)));
    }

    #[gpui_kit::test]
    fn preview_switches_between_dialog_and_fullscreen_without_reopening_the_player(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
            MediaViewer::register(cx);
        });
        let (runtime, _fake) = cx.update(test_support::install);
        let clicks = Rc::new(Cell::new(0));
        let (root, window) = {
            let clicks = clicks.clone();
            cx.add_window_view(move |window, cx| {
                let background = cx.new(|_| ViewerBackground { clicks });
                Root::new(background, window, cx)
            })
        };
        let viewer = window.update(|_, cx| {
            root.read(cx)
                .plugin::<MediaViewer>()
                .expect("media viewer plugin")
        });
        window.update(|window, cx| {
            assert!(!MediaViewer::modal_active(window, cx));
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test_in(
                    MediaPreviewMode::Dialog,
                    vec![playback_item("mode-video", "clip.webm", AssetType::Video)],
                    0,
                    None,
                    window,
                    cx,
                );
            });
            assert!(MediaViewer::modal_active(window, cx));
        });
        render_frames(window);
        let player = window
            .update(|_, cx| runtime.read(cx).current().map(|session| session.id()))
            .expect("player session");
        window.update(|window, cx| {
            assert!(window.try_find("media-viewer-panel").is_some());
            assert!(window.try_find("media-viewer-info").is_none());
            window.click("media-viewer-expand", cx);
        });
        render_frames(window);
        assert_eq!(
            session_mode(window, &viewer),
            Some(MediaPreviewMode::Fullscreen)
        );
        window.update(|window, cx| {
            assert!(window.try_find("media-viewer-panel").is_none());
            window.press("escape", cx);
        });
        render_frames(window);
        assert_eq!(
            session_mode(window, &viewer),
            Some(MediaPreviewMode::Dialog)
        );
        window.update(|window, cx| window.press("f", cx));
        render_frames(window);
        window.update(|window, cx| window.click("media-viewer-restore", cx));
        render_frames(window);
        assert_eq!(
            session_mode(window, &viewer),
            Some(MediaPreviewMode::Dialog)
        );
        assert_eq!(
            window.update(|_, cx| runtime.read(cx).current().map(|session| session.id())),
            Some(player)
        );
        window.simulate_click(point(px(4.), px(4.)), Modifiers::default());
        render_frames(window);
        assert_eq!(session_mode(window, &viewer), None);
        assert_eq!(clicks.get(), 0);
        assert!(!window.update(MediaViewer::modal_active));
    }

    #[gpui_kit::test]
    fn dismissing_closes_at_once_without_returning_to_the_old_page(cx: &mut TestAppContext) {
        cx.update(|cx| {
            install_theme(cx);
            MediaViewer::register(cx);
        });
        let restored = Rc::new(Cell::new(0));
        let (root, window) = cx.add_window_view(|window, cx| {
            let background = cx.new(|_| ViewerBackground {
                clicks: Rc::new(Cell::new(0)),
            });
            Root::new(background, window, cx)
        });
        window.update(|window, cx| {
            let viewer = root
                .read(cx)
                .plugin::<MediaViewer>()
                .expect("media viewer plugin");
            let hook = restored.clone();
            let origin = ViewerOrigin::new("old".into(), Bounds::default(), cx.focus_handle())
                .on_restore_focus(move |_, _| hook.set(hook.get() + 1));
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test(vec![image_item("old")], 0, Some(origin), window, cx);
            });
            assert!(MediaViewer::modal_active(window, cx));
            MediaViewer::dismiss(window, cx);
            assert!(!MediaViewer::modal_active(window, cx));
        });
        assert_eq!(restored.get(), 0);
    }

    #[gpui_kit::test]
    fn closing_empties_the_image_cache(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (viewer, window) = cx.add_window_view(MediaViewer::new);
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(8, 4, image::Rgba([1, 2, 3, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("png");
        let item = MediaItem::new(
            "counted",
            "counted",
            AssetType::Image,
            MediaSource::Encoded(bytes.into()),
        )
        .revision(1);
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_session(
                    SessionRequest {
                        app: Some(harness.handle()),
                        items: vec![item],
                        index: 0,
                        origin: None,
                        compare: None,
                        mode: MediaPreviewMode::Dialog,
                    },
                    window,
                    cx,
                );
            });
        });
        render_frames(window);
        let resident = |window: &mut gpui::VisualTestContext| {
            window.update(|_, cx| {
                let cache = viewer.read(cx).cache.clone().expect("viewer cache");
                cache.read(cx).resident_bytes()
            })
        };
        assert!(resident(window) > 0);
        window.update(|window, cx| window.press("escape", cx));
        render_frames(window);
        assert_eq!(session_mode(window, &viewer), None);
        assert_eq!(resident(window), 0);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn escape_closes_a_preview_that_opened_in_fullscreen(cx: &mut TestAppContext) {
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (viewer, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            viewer.start_for_test(vec![image_item("direct")], 0, None, window, cx);
            viewer
        });
        render_frames(window);
        window.update(|window, cx| window.press("escape", cx));
        render_frames(window);
        assert_eq!(session_mode(window, &viewer), None);
    }

    #[gpui_kit::test]
    fn zoom_works_in_fullscreen_only_and_requests_a_sharper_image(cx: &mut TestAppContext) {
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (viewer, window) = cx.add_window_view(|window, cx| {
            let mut viewer = MediaViewer::new(window, cx);
            let origin = ViewerOrigin::new(
                "zoomed".into(),
                Bounds::default(),
                window.focused(cx).unwrap_or_else(|| cx.focus_handle()),
            )
            .thumbnail(placeholder(8000, 4000));
            viewer.start_for_test_in(
                MediaPreviewMode::Dialog,
                vec![image_item("zoomed")],
                0,
                Some(origin),
                window,
                cx,
            );
            viewer
        });
        render_frames(window);
        let frame = |window: &mut gpui::VisualTestContext| {
            window.update(|window, cx| {
                let viewer = viewer.read(cx);
                let session = viewer.session.as_ref().expect("session");
                viewer
                    .current_request(session, window.scale_factor(), cx)
                    .expect("request")
                    .frame
            })
        };
        let dialog = frame(window);
        window.update(|window, cx| window.press("+", cx));
        assert_eq!(frame(window), dialog, "the dialog does not zoom");
        window.update(|window, cx| window.press("f", cx));
        render_frames(window);
        assert_eq!(
            frame(window),
            dialog,
            "both modes share one decoded image size"
        );
        let disabled = |window: &mut gpui::VisualTestContext| {
            window.update(|window, _| {
                ["zoom-out", "zoom-in", "zoom-fit"].map(|name| {
                    window
                        .find(format!("media-viewer-{name}"))
                        .disabled()
                        .unwrap_or_default()
                })
            })
        };
        assert_eq!(disabled(window), [true, false, true]);
        window.update(|window, cx| window.click("media-viewer-zoom-in", cx));
        render_frames(window);
        assert!(frame(window).width > dialog.width);
        assert_eq!(disabled(window), [false, false, false]);
        window.update(|window, cx| window.click("media-viewer-zoom-fit", cx));
        render_frames(window);
        assert_eq!(frame(window), dialog);
    }

    #[gpui_kit::test]
    fn closing_before_the_source_resolves_never_starts_playback(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (runtime, _fake) = cx.update(test_support::install);
        let (viewer, window) = cx.add_window_view(MediaViewer::new);
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test(
                    vec![playback_item("late", "late.webm", AssetType::Video)],
                    0,
                    None,
                    window,
                    cx,
                );
                viewer.request_close(window, cx);
            });
        });
        window.run_until_parked();
        assert!(window.update(|_, cx| viewer.read(cx).is_open()));
        assert!(window.update(|_, cx| runtime.read(cx).current().is_none()));
        assert!(window.update(|_, cx| viewer.read(cx).player.is_none()));
    }

    #[gpui_kit::test]
    fn dialog_accepts_input_once_it_has_faded_in(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let motion = cx.update(|cx| cx.global::<AppTheme>().style.motion.clone());
        let (viewer, window) = cx.add_window_view(MediaViewer::new);
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_for_test_in(
                    MediaPreviewMode::Dialog,
                    vec![image_item("faded")],
                    0,
                    None,
                    window,
                    cx,
                );
            });
        });
        let step = Duration::from_millis(10);
        let mut elapsed = Duration::ZERO;
        let open = |window: &mut gpui::VisualTestContext| {
            window.update(|window, cx| {
                window.render_frame(cx);
                viewer
                    .read(cx)
                    .session
                    .as_ref()
                    .is_some_and(|session| session.phase == ViewerPhase::Open)
            })
        };
        while !open(window) && elapsed < motion.slow {
            window.background_executor.advance_clock(step);
            window.run_until_parked();
            elapsed += step;
        }
        assert!(elapsed >= motion.fast, "opened after {elapsed:?}");
        assert!(elapsed < motion.normal, "opened after {elapsed:?}");
    }

    #[gpui_kit::test]
    fn finished_decodes_do_not_cut_the_zoom_delay_short(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (viewer, window) = cx.add_window_view(MediaViewer::new);
        window.update(|window, cx| {
            viewer.update(cx, |viewer, cx| {
                viewer.start_session(
                    SessionRequest {
                        app: Some(harness.handle()),
                        items: vec![sized_image_item("delayed")],
                        index: 0,
                        origin: None,
                        compare: None,
                        mode: MediaPreviewMode::Fullscreen,
                    },
                    window,
                    cx,
                );
            });
        });
        render_frames(window);
        let waiting = |window: &mut gpui::VisualTestContext| {
            window.update(|_, cx| viewer.read(cx).interest_task.is_some())
        };
        window.update(|window, cx| window.press("+", cx));
        assert!(waiting(window));
        window.update(|_, cx| {
            let cache = viewer.read(cx).cache.clone().expect("viewer cache");
            cache.update(cx, |_, cx| cx.notify());
        });
        window.run_until_parked();
        assert!(waiting(window));
        render_frames(window);
        assert!(!waiting(window));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn unfinished_image_shows_its_placeholder_and_is_requested_alone(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(install_theme);
        let focus = cx.update(|cx| cx.focus_handle());
        let (viewer, window) = cx.add_window_view(MediaViewer::new);
        let mut open = |origin: Option<ViewerOrigin>| {
            window.update(|window, cx| {
                viewer.update(cx, |viewer, cx| {
                    viewer.cache =
                        Some(cx.new(|cx| ThumbnailCache::new(harness.handle(), 1 << 20, cx)));
                    viewer.start_for_test(
                        vec![file_item("one"), file_item("two"), file_item("three")],
                        1,
                        origin,
                        window,
                        cx,
                    );
                    let session = viewer.session.as_ref().expect("session");
                    let (visible, prefetch) = viewer.requests(session, 1., cx);
                    let shown = viewer
                        .current_presentation(session, 1., cx)
                        .is_some_and(|presentation| presentation.image().is_some());
                    assert!(prefetch.is_empty());
                    let requests = visible
                        .iter()
                        .map(|request| (request.item.id().clone(), request.tier))
                        .collect::<Vec<_>>();
                    (requests, shown)
                })
            })
        };
        let two = ElementId::from("two");
        assert_eq!(open(None), (vec![(two.clone(), DecodeTier::Viewer)], false));
        let origin =
            ViewerOrigin::new(two.clone(), Bounds::default(), focus).thumbnail(placeholder(80, 40));
        assert_eq!(open(Some(origin)), (vec![(two, DecodeTier::Viewer)], true));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }
}
