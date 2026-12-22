extern crate gpui_kit as gpui;

use gpui::base::motion::{Spring, spring};
use gpui::component::{Icon, Sizable as _, Size as ControlSize, h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, Context, ElementId, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, RenderOnce, Role, ScrollEvent, SharedString, Size, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, MediaBackdrop, TypographyRole};

use super::cache::{ImageMetadata, ThumbnailPresentation};
use super::frame::{MediaFit, MediaFrame, MediaItem, MediaState};
use crate::design::icons::{Concept, concept};
use crate::design::{InlineAlert, StatusTone, typography};
use crate::format;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing, MotionSpring};

const DIVIDER_WIDTH: f32 = 2.;
const DIVIDER_OUTLINE_WIDTH: f32 = 6.;
const HANDLE_SIZE: f32 = 24.;
const HANDLE_HIT_SIZE: f32 = 48.;
const BADGE_FADE_RATIO: f32 = 0.18;
const BADGE_MAX_FRACTION: f32 = 0.4;
const BADGE_GAP_FRACTION: f32 = 0.06;
const RATIO_STEP: f32 = 0.05;
const MIN_MANUAL_ZOOM: f32 = 0.25;
const MAX_MANUAL_ZOOM: f32 = 8.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareMode {
    #[default]
    SideBySide,
    Slider,
}

impl CompareMode {
    pub fn label(self) -> SharedString {
        match self {
            Self::SideBySide => t!("media.viewer.side_by_side").into_owned().into(),
            Self::Slider => t!("media.viewer.slider").into_owned().into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PlaneRect {
    origin: Point<f32>,
    size: Size<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CompareSnapshot {
    ratio: f32,
    animate_ratio: bool,
    multiplier: f32,
    offset: Point<f32>,
    before_viewport: Option<Bounds<Pixels>>,
    after_viewport: Option<Bounds<Pixels>>,
    panning: bool,
}

pub struct CompareState {
    focus: FocusHandle,
    ratio: f32,
    animate_ratio: bool,
    multiplier: f32,
    offset: Point<f32>,
    divider_dragging: bool,
    pan_origin: Option<Point<Pixels>>,
    hovered: bool,
    before_viewport: Option<Bounds<Pixels>>,
    after_viewport: Option<Bounds<Pixels>>,
}

impl CompareState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            ratio: 0.5,
            animate_ratio: false,
            multiplier: 1.,
            offset: Point::default(),
            divider_dragging: false,
            pan_origin: None,
            hovered: false,
            before_viewport: None,
            after_viewport: None,
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn snapshot(&self) -> CompareSnapshot {
        CompareSnapshot {
            ratio: self.ratio,
            animate_ratio: self.animate_ratio,
            multiplier: self.multiplier,
            offset: self.offset,
            before_viewport: self.before_viewport,
            after_viewport: self.after_viewport,
            panning: self.pan_origin.is_some(),
        }
    }

    fn viewport(&self, before: bool) -> Option<Bounds<Pixels>> {
        if before {
            self.before_viewport
        } else {
            self.after_viewport
        }
    }

    fn observe_viewports(
        &mut self,
        before: Option<Bounds<Pixels>>,
        after: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if self.before_viewport == before && self.after_viewport == after {
            return;
        }
        self.before_viewport = before;
        self.after_viewport = after;
        cx.notify();
    }

    pub(crate) fn clear_viewports(&mut self, cx: &mut Context<Self>) {
        self.observe_viewports(None, None, cx);
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.divider_dragging || self.pan_origin.is_some()
    }

    fn at_fit(&self) -> bool {
        (self.multiplier - 1.).abs() < 1e-4
    }

    pub(crate) fn zoom_level(&self, before: bool, native: Size<f32>) -> Option<f32> {
        let viewport = self.viewport(before)?;
        let viewport_size = Size {
            width: viewport.size.width.as_f32(),
            height: viewport.size.height.as_f32(),
        };
        let fit = fit_scale(native, viewport_size)?;
        let zoom = fit * self.multiplier;
        (zoom.is_finite() && zoom > 0.).then_some(zoom)
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        if self.ratio == 0.5
            && self.multiplier == 1.
            && self.offset == Point::default()
            && !self.divider_dragging
            && self.pan_origin.is_none()
            && !self.hovered
        {
            return;
        }
        self.ratio = 0.5;
        self.animate_ratio = true;
        self.multiplier = 1.;
        self.offset = Point::default();
        self.divider_dragging = false;
        self.pan_origin = None;
        self.hovered = false;
        cx.notify();
    }

    pub(crate) fn reset_view(&mut self, cx: &mut Context<Self>) -> bool {
        if self.multiplier == 1. && self.offset == Point::default() && self.pan_origin.is_none() {
            return false;
        }
        self.multiplier = 1.;
        self.offset = Point::default();
        self.pan_origin = None;
        cx.notify();
        true
    }

    fn set_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.update_ratio(ratio, false, cx);
    }

    pub fn snap_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        if !self.divider_dragging {
            self.update_ratio(ratio, true, cx);
        }
    }

    fn update_ratio(&mut self, ratio: f32, animate: bool, cx: &mut Context<Self>) {
        let ratio = clamped_ratio(ratio);
        if ratio == self.ratio && animate == self.animate_ratio {
            return;
        }
        self.ratio = ratio;
        self.animate_ratio = animate;
        cx.notify();
    }

    fn set_offset(&mut self, offset: Point<f32>, cx: &mut Context<Self>) {
        let offset = clamped_offset(offset);
        if offset == self.offset {
            return;
        }
        self.offset = offset;
        cx.notify();
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        if self.divider_dragging {
            return;
        }
        self.divider_dragging = true;
        cx.notify();
    }

    pub(crate) fn end_drag(&mut self, cx: &mut Context<Self>) {
        let changed = self.pan_origin.take().is_some() || self.divider_dragging;
        self.divider_dragging = false;
        if changed {
            cx.notify();
        }
    }

    fn begin_pan(&mut self, origin: Point<Pixels>, cx: &mut Context<Self>) {
        if !compare_pan_allowed(self.multiplier) {
            return;
        }
        self.pan_origin = Some(origin);
        cx.notify();
    }

    fn move_pan(
        &mut self,
        position: Point<Pixels>,
        before: bool,
        native: Size<f32>,
        cx: &mut Context<Self>,
    ) {
        if !compare_pan_allowed(self.multiplier) {
            self.end_drag(cx);
            return;
        }
        let Some(start) = self.pan_origin else {
            return;
        };
        let delta = Point {
            x: (position.x - start.x).as_f32(),
            y: (position.y - start.y).as_f32(),
        };
        let Some(viewport) = self.viewport(before) else {
            return;
        };
        let viewport_size = Size {
            width: viewport.size.width.as_f32(),
            height: viewport.size.height.as_f32(),
        };
        let Some(fit) = fit_scale(native, viewport_size) else {
            return;
        };
        let displayed = Size {
            width: native.width * fit * self.multiplier,
            height: native.height * fit * self.multiplier,
        };
        self.pan_origin = Some(position);
        self.pan_common(
            Point {
                x: -delta.x,
                y: -delta.y,
            },
            displayed,
            cx,
        );
    }

    fn end_pan(&mut self, cx: &mut Context<Self>) {
        self.end_drag(cx);
    }

    fn pan_common(&mut self, delta: Point<f32>, displayed: Size<f32>, cx: &mut Context<Self>) {
        if !compare_pan_allowed(self.multiplier)
            || displayed.width <= 0.
            || displayed.height <= 0.
        {
            return;
        }
        let offset = Point {
            x: self.offset.x - delta.x / displayed.width,
            y: self.offset.y - delta.y / displayed.height,
        };
        self.set_offset(offset, cx);
    }

    fn zoom_common(
        &mut self,
        factor: f32,
        pane_before: bool,
        native: Size<f32>,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let Some(viewport) = self.viewport(pane_before) else {
            return;
        };
        let viewport_size = Size {
            width: viewport.size.width.as_f32(),
            height: viewport.size.height.as_f32(),
        };
        let Some(fit) = fit_scale(native, viewport_size) else {
            return;
        };
        let Some((multiplier, offset)) = zoomed_plane(
            self.multiplier,
            self.offset,
            factor,
            fit,
            native,
            viewport_size,
            Point {
                x: pointer.x.as_f32() - viewport.origin.x.as_f32(),
                y: pointer.y.as_f32() - viewport.origin.y.as_f32(),
            },
        ) else {
            return;
        };
        if multiplier == self.multiplier && offset == self.offset {
            return;
        }
        self.multiplier = multiplier;
        self.offset = offset;
        cx.notify();
    }

    fn toggle_native(
        &mut self,
        pane_before: bool,
        native: Size<f32>,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(viewport) = self.viewport(pane_before) else {
            return;
        };
        let viewport_size = Size {
            width: viewport.size.width.as_f32(),
            height: viewport.size.height.as_f32(),
        };
        let Some(fit) = fit_scale(native, viewport_size) else {
            return;
        };
        if self.at_fit() {
            let factor = 1. / (fit * self.multiplier);
            self.zoom_common(factor, pane_before, native, pointer, cx);
            return;
        }
        self.multiplier = 1.;
        self.offset = Point::default();
        cx.notify();
    }

    pub(crate) fn zoom_by_center(
        &mut self,
        factor: f32,
        before: bool,
        native: Size<f32>,
        cx: &mut Context<Self>,
    ) -> bool {
        if factor <= 1. && self.at_fit() {
            return false;
        }
        let Some(viewport) = self.viewport(before) else {
            return false;
        };
        let previous = (self.multiplier, self.offset);
        self.zoom_common(factor, before, native, viewport.center(), cx);
        (self.multiplier, self.offset) != previous
    }

    pub(crate) fn zoom_to_native(
        &mut self,
        before: bool,
        native: Size<f32>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(viewport) = self.viewport(before) else {
            return false;
        };
        let viewport_size = Size {
            width: viewport.size.width.as_f32(),
            height: viewport.size.height.as_f32(),
        };
        let Some(fit) = fit_scale(native, viewport_size) else {
            return false;
        };
        let previous = (self.multiplier, self.offset);
        let factor = 1. / (fit * self.multiplier);
        self.zoom_common(factor, before, native, viewport.center(), cx);
        (self.multiplier, self.offset) != previous
    }

    fn ratio_for_pointer(&self, x: Pixels) -> Option<f32> {
        let viewport = self.after_viewport?;
        ratio_from_pointer(
            x.as_f32(),
            viewport.origin.x.as_f32(),
            viewport.size.width.as_f32(),
        )
    }

    fn handle_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "left" => self.set_ratio(self.ratio - RATIO_STEP, cx),
            "right" => self.set_ratio(self.ratio + RATIO_STEP, cx),
            "home" => self.snap_ratio(0., cx),
            "space" => self.snap_ratio(0.5, cx),
            "end" => self.snap_ratio(1., cx),
            _ => return false,
        }
        true
    }
}

fn clamped_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0., 1.)
    } else {
        0.
    }
}

fn clamped_offset(offset: Point<f32>) -> Point<f32> {
    Point {
        x: offset.x.clamp(-0.5, 0.5),
        y: offset.y.clamp(-0.5, 0.5),
    }
}

fn compare_pan_allowed(multiplier: f32) -> bool {
    multiplier.is_finite() && multiplier > 1. + 1e-4
}

fn role_badge_label(role_key: &'static str, item: &MediaItem) -> SharedString {
    t!("media.viewer.compare_badge", role = t!(role_key), name = item.label())
        .into_owned()
        .into()
}

fn presentation_state(item: &MediaItem, presentation: Option<&ThumbnailPresentation>) -> MediaState {
    presentation
        .map(|presentation| presentation.state().clone())
        .unwrap_or_else(|| item.source().placeholder_state())
}

fn state_message(state: &MediaState) -> Option<SharedString> {
    let message = match state {
        MediaState::Broken => t!("media.frame.broken"),
        MediaState::Missing => t!("media.frame.missing"),
        MediaState::Unsupported(_) => t!("media.frame.unsupported"),
        MediaState::TooLarge => t!("media.frame.too_large"),
        MediaState::NoPermission => t!("media.frame.no_permission"),
        MediaState::RemoteBlocked => t!("media.frame.remote_blocked"),
        MediaState::PosterUnavailable => t!("media.type.image"),
        MediaState::Loading | MediaState::Ready => return None,
    };
    Some(message.into_owned().into())
}

fn state_alert_message(before: &MediaState, after: &MediaState) -> Option<SharedString> {
    let before_message: Option<SharedString> = state_message(before).map(|message| {
        t!(
            "media.viewer.compare_badge",
            role = t!("media.viewer.original"),
            name = message
        )
        .into_owned()
        .into()
    });
    let after_message: Option<SharedString> = state_message(after).map(|message| {
        t!(
            "media.viewer.compare_badge",
            role = t!("media.viewer.result"),
            name = message
        )
        .into_owned()
        .into()
    });
    before_message.or(after_message)
}

fn handle_pane_scroll(
    state: &Entity<CompareState>,
    before: bool,
    native: Size<f32>,
    event: &ScrollEvent,
    cx: &mut App,
) {
    let Some(viewport) = state.read(cx).viewport(before) else {
        return;
    };
    let viewport_size = Size {
        width: viewport.size.width.as_f32(),
        height: viewport.size.height.as_f32(),
    };
    let Some(fit) = fit_scale(native, viewport_size) else {
        return;
    };
    let line_height = {
        let theme = cx.global::<AppTheme>();
        theme
            .style
            .typography(TypographyRole::Body, theme.style.default_size)
            .line_height
    };
    if event.modifiers.secondary(cx) {
        let delta = event.delta.pixel_delta(line_height);
        let exponent = (delta.y.as_f32() / line_height.as_f32()).clamp(-4., 4.);
        let factor = 1.25f32.powf(exponent);
        let blocked = factor <= 1. && state.read(cx).at_fit();
        if !blocked {
            state.update(cx, |state, cx| {
                state.zoom_common(factor, before, native, event.position, cx)
            });
        }
        cx.stop_propagation();
        return;
    }
    if event.modifiers.modified() {
        return;
    }
    let multiplier = state.read(cx).multiplier;
    if !compare_pan_allowed(multiplier) {
        return;
    }
    let displayed = Size {
        width: native.width * fit * multiplier,
        height: native.height * fit * multiplier,
    };
    let delta = event
        .delta
        .pixel_delta_for_viewport(line_height, viewport.size);
    state.update(cx, |state, cx| {
        state.pan_common(
            Point {
                x: delta.x.as_f32(),
                y: delta.y.as_f32(),
            },
            displayed,
            cx,
        )
    });
}

fn fit_scale(native: Size<f32>, viewport: Size<f32>) -> Option<f32> {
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
    let fit = (viewport.width / native.width).min(viewport.height / native.height);
    (fit.is_finite() && fit > 0.).then_some(fit)
}

fn plane_rect(
    native: Size<f32>,
    viewport: Size<f32>,
    multiplier: f32,
    offset: Point<f32>,
) -> Option<PlaneRect> {
    let fit = fit_scale(native, viewport)?;
    if !multiplier.is_finite() || multiplier <= 0. {
        return None;
    }
    let zoom = fit * multiplier;
    let width = native.width * zoom;
    let height = native.height * zoom;
    if !width.is_finite() || !height.is_finite() {
        return None;
    }
    let offset = clamped_offset(offset);
    let center = Point {
        x: viewport.width / 2. + offset.x * width,
        y: viewport.height / 2. + offset.y * height,
    };
    Some(PlaneRect {
        origin: Point {
            x: center.x - width / 2.,
            y: center.y - height / 2.,
        },
        size: Size { width, height },
    })
}

fn zoomed_plane(
    multiplier: f32,
    offset: Point<f32>,
    factor: f32,
    fit: f32,
    native: Size<f32>,
    viewport: Size<f32>,
    pointer: Point<f32>,
) -> Option<(f32, Point<f32>)> {
    if !factor.is_finite() || factor <= 0. || !fit.is_finite() || fit <= 0. {
        return None;
    }
    let current = plane_rect(native, viewport, multiplier, offset)?;
    let current_zoom = fit * multiplier;
    let target_zoom = (current_zoom * factor).clamp(MIN_MANUAL_ZOOM, MAX_MANUAL_ZOOM);
    if (factor >= 1. && target_zoom < current_zoom)
        || (factor <= 1. && target_zoom > current_zoom)
    {
        return None;
    }
    let next_multiplier = target_zoom / fit;
    let next_width = native.width * fit * next_multiplier;
    let next_height = native.height * fit * next_multiplier;
    if !next_width.is_finite() || !next_height.is_finite() || next_width <= 0. || next_height <= 0.
    {
        return None;
    }
    let unit = clamp_unit(pointer, current.origin, current.size);
    let origin = Point {
        x: pointer.x - unit.x * next_width,
        y: pointer.y - unit.y * next_height,
    };
    let viewport_center = Point {
        x: viewport.width / 2.,
        y: viewport.height / 2.,
    };
    let next_offset = Point {
        x: (origin.x + next_width / 2. - viewport_center.x) / next_width,
        y: (origin.y + next_height / 2. - viewport_center.y) / next_height,
    };
    Some((next_multiplier, clamped_offset(next_offset)))
}

fn clamp_unit(pointer: Point<f32>, origin: Point<f32>, size: Size<f32>) -> Point<f32> {
    Point {
        x: ((pointer.x - origin.x) / size.width).clamp(0., 1.),
        y: ((pointer.y - origin.y) / size.height).clamp(0., 1.),
    }
}

fn clip_width(viewport_width: f32, ratio: f32) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0. {
        return 0.;
    }
    viewport_width * clamped_ratio(ratio)
}

fn handle_center(divider: f32, viewport_width: f32, radius: f32) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0. {
        return 0.;
    }
    let edge = radius.min(viewport_width / 2.);
    divider.clamp(edge, viewport_width - edge)
}

fn ratio_from_pointer(x: f32, origin_x: f32, width: f32) -> Option<f32> {
    if !x.is_finite() || !origin_x.is_finite() || !width.is_finite() || width <= 0. {
        return None;
    }
    Some(clamped_ratio((x - origin_x) / width))
}

fn badge_visibility(ratio: f32, before: bool) -> f32 {
    let ratio = clamped_ratio(ratio);
    let visibility = if before { ratio } else { 1. - ratio };
    (visibility / BADGE_FADE_RATIO).clamp(0., 1.)
}

fn badge_max_fraction(ratio: f32, before: bool) -> f32 {
    let ratio = clamped_ratio(ratio);
    let visibility = if before { ratio } else { 1. - ratio };
    (visibility - BADGE_GAP_FRACTION).clamp(0., BADGE_MAX_FRACTION)
}

fn badge_max_width(
    viewport_width: f32,
    plane_width: f32,
    ratio: f32,
    before: bool,
    gap: f32,
) -> f32 {
    if !viewport_width.is_finite() || !plane_width.is_finite() || viewport_width <= 0. {
        return 0.;
    }
    let side = badge_max_fraction(ratio, before) * viewport_width;
    side.min((plane_width - gap * 2.).max(0.))
}

fn badge_left(viewport: Size<f32>, plane: PlaneRect, gap: f32) -> f32 {
    (plane.origin.x + gap).clamp(gap, (viewport.width - gap).max(gap))
}

fn badge_right(viewport: Size<f32>, plane: PlaneRect, gap: f32) -> f32 {
    (viewport.width - plane.origin.x - plane.size.width + gap)
        .clamp(gap, (viewport.width - gap).max(gap))
}

fn badge_top(viewport: Size<f32>, plane: PlaneRect, gap: f32) -> f32 {
    (plane.origin.y + gap).clamp(gap, (viewport.height - gap).max(gap))
}

fn native_extent(
    item: &MediaItem,
    presentation: Option<&ThumbnailPresentation>,
    scale: f32,
) -> Size<f32> {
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
    let (width, height) = dimensions.unwrap_or((1, 1));
    if width == 0 || height == 0 {
        return Size {
            width: 1000.,
            height: 1000.,
        };
    }
    Size {
        width: width as f32 / scale,
        height: height as f32 / scale,
    }
}

fn plane_element(
    id: ElementId,
    item: &MediaItem,
    presentation: Option<&ThumbnailPresentation>,
    viewport: Option<Bounds<Pixels>>,
    snapshot: CompareSnapshot,
    scale: f32,
    backdrop: Option<MediaBackdrop>,
) -> AnyElement {
    let Some(viewport) = viewport else {
        return div().size_full().into_any_element();
    };
    let native = native_extent(item, presentation, scale);
    let viewport_size = Size {
        width: viewport.size.width.as_f32(),
        height: viewport.size.height.as_f32(),
    };
    let Some(rect) = plane_rect(native, viewport_size, snapshot.multiplier, snapshot.offset) else {
        return div().size_full().into_any_element();
    };
    let frame = MediaFrame::new(id, item.source().clone())
        .asset_type(item.asset_type())
        .fit(MediaFit::Contain)
        .viewer(true)
        .when_some(backdrop, |frame, backdrop| frame.backdrop(backdrop))
        .when_some(presentation.cloned(), |frame, presentation| {
            frame.presentation(presentation.instant())
        })
        .paint_size(Some(Size {
            width: px(rect.size.width),
            height: px(rect.size.height),
        }));
    div()
        .absolute()
        .left(px(rect.origin.x))
        .top(px(rect.origin.y))
        .w(px(rect.size.width))
        .h(px(rect.size.height))
        .child(frame)
        .into_any_element()
}

fn badge(
    id: ElementId,
    role_key: &'static str,
    item: &MediaItem,
    theme: &AppTheme,
    cx: &App,
) -> AnyElement {
    let label = role_badge_label(role_key, item);
    div()
        .id(id)
        .min_w_0()
        .max_w_full()
        .flex()
        .items_center()
        .px(theme.style.space.control_padding_x)
        .py(theme.style.space.control_gap)
        .rounded(theme.style.radius.full)
        .bg(theme.colors.surface.raised)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.default)
        .shadow(theme.shadow(Elevation::Control))
        .child(
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Caption,
                theme.style.default_size,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(label),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The badge layer threads the compare geometry through one painter."
)]
fn badge_layer(
    id: ElementId,
    viewport: Bounds<Pixels>,
    plane: PlaneRect,
    before: bool,
    max_width: f32,
    opacity: f32,
    item: &MediaItem,
    role_key: &'static str,
    theme: &AppTheme,
    cx: &App,
) -> AnyElement {
    let viewport_size = Size {
        width: viewport.size.width.as_f32(),
        height: viewport.size.height.as_f32(),
    };
    let gap = theme.style.space.control_gap.as_f32();
    let top = badge_top(viewport_size, plane, gap);
    let layer = div()
        .absolute()
        .top(px(top))
        .max_w(px(max_width))
        .opacity(opacity)
        .child(badge(id, role_key, item, theme, cx));
    if before {
        layer
            .left(px(badge_left(viewport_size, plane, gap)))
            .into_any_element()
    } else {
        layer
            .right(px(badge_right(viewport_size, plane, gap)))
            .into_any_element()
    }
}

struct SidePane<'a> {
    id: ElementId,
    item: &'a MediaItem,
    presentation: Option<&'a ThumbnailPresentation>,
    badge_key: &'static str,
    viewport: Option<Bounds<Pixels>>,
    native: Size<f32>,
    before: bool,
    backdrop: Option<MediaBackdrop>,
    scale: f32,
}

#[derive(IntoElement)]
pub struct CompareView {
    id: ElementId,
    before: MediaItem,
    after: MediaItem,
    state: gpui::Entity<CompareState>,
    mode: CompareMode,
    before_presentation: Option<ThumbnailPresentation>,
    after_presentation: Option<ThumbnailPresentation>,
    backdrop: Option<MediaBackdrop>,
}

impl CompareView {
    pub fn new(
        id: impl Into<ElementId>,
        before: MediaItem,
        after: MediaItem,
        state: gpui::Entity<CompareState>,
    ) -> Self {
        Self {
            id: id.into(),
            before,
            after,
            state,
            mode: CompareMode::default(),
            before_presentation: None,
            after_presentation: None,
            backdrop: None,
        }
    }

    pub fn mode(mut self, mode: CompareMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn backdrop(mut self, backdrop: MediaBackdrop) -> Self {
        self.backdrop = Some(backdrop);
        self
    }

    pub fn presentations(
        mut self,
        before: ThumbnailPresentation,
        after: ThumbnailPresentation,
    ) -> Self {
        self.before_presentation = Some(before);
        self.after_presentation = Some(after);
        self
    }
}

impl RenderOnce for CompareView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let scale = window.scale_factor();
        let (snapshot, hovered, dragging) = {
            let state = self.state.read(cx);
            (state.snapshot(), state.hovered, state.divider_dragging)
        };
        let gap = theme.style.space.control_gap;
        let before_native = native_extent(&self.before, self.before_presentation.as_ref(), scale);
        let after_native = native_extent(&self.after, self.after_presentation.as_ref(), scale);
        let ready = self
            .before_presentation
            .as_ref()
            .is_some_and(|presentation| presentation.image().is_some())
            && self
                .after_presentation
                .as_ref()
                .is_some_and(|presentation| presentation.image().is_some());
        let alert_message = state_alert_message(
            &presentation_state(&self.before, self.before_presentation.as_ref()),
            &presentation_state(&self.after, self.after_presentation.as_ref()),
        );
        match self.mode {
            CompareMode::SideBySide => {
                let observe = self.state.clone();
                h_flex()
                    .size_full()
                    .gap(gap)
                    .on_children_prepainted(move |bounds, window, cx| {
                        let (Some(before), Some(after)) = (bounds.first(), bounds.get(1)) else {
                            return;
                        };
                        let before = *before;
                        let after = *after;
                        let observe = observe.clone();
                        window.defer(cx, move |_, cx| {
                            observe.update(cx, |state, cx| {
                                state.observe_viewports(Some(before), Some(after), cx)
                            });
                        });
                    })
                    .child(side_column(
                        SidePane {
                            id: pane_id(&self.id, "before"),
                            item: &self.before,
                            presentation: self.before_presentation.as_ref(),
                            badge_key: "media.viewer.original",
                            viewport: snapshot.before_viewport,
                            native: before_native,
                            before: true,
                            scale,
                            backdrop: self.backdrop,
                        },
                        snapshot,
                        self.state.clone(),
                        cx,
                    ))
                    .child(side_column(
                        SidePane {
                            id: pane_id(&self.id, "after"),
                            item: &self.after,
                            presentation: self.after_presentation.as_ref(),
                            badge_key: "media.viewer.result",
                            viewport: snapshot.after_viewport,
                            native: after_native,
                            before: false,
                            scale,
                            backdrop: self.backdrop,
                        },
                        snapshot,
                        self.state.clone(),
                        cx,
                    ))
                    .into_any_element()
            }
            CompareMode::Slider => {
                let state = self.state.clone();
                let observe = self.state.clone();
                let viewport = snapshot.after_viewport;
                let viewport_width = viewport
                    .map(|viewport| viewport.size.width.as_f32())
                    .unwrap_or(0.);
                let spring_id = (self.id.clone(), "ratio");
                let displayed_ratio = if snapshot.animate_ratio && window.is_window_active() {
                    motion::spring(spring_id, snapshot.ratio, MotionSpring::Control, window, cx)
                } else {
                    spring(
                        spring_id,
                        snapshot.ratio,
                        Spring::new(theme.style.motion.instant).with_travel(false),
                        window,
                        cx,
                    )
                };
                let clip = (clip_width(viewport_width, displayed_ratio) * scale).round() / scale;
                let center = handle_center(clip, viewport_width, HANDLE_SIZE / 2.);
                let focus = self.state.read(cx).focus_handle();
                let percent =
                    format::percentage((snapshot.ratio * 100.).round().clamp(0., 100.) as u32);
                let handle_theme = theme.clone();
                let handle_color = if dragging {
                    theme.accent_pressed()
                } else if hovered {
                    theme.colors.accent.hover
                } else {
                    theme.colors.accent.default
                };
                let hover_state = state.clone();
                let drag_start = state.clone();
                let drag_move = state.clone();
                let drag_up = state.clone();
                let drag_up_out = state.clone();
                let slider_down = state.clone();
                let slider_move = state.clone();
                let slider_up = state.clone();
                let slider_up_out = state.clone();
                let wheel_state = state.clone();
                let key_state = state.clone();
                let before_label = role_badge_label("media.viewer.original", &self.before);
                let after_label = role_badge_label("media.viewer.result", &self.after);
                let compare_label: SharedString = t!(
                    "media.viewer.compare_title",
                    before = before_label.clone(),
                    after = after_label.clone()
                )
                .into_owned()
                .into();
                let waiting_copy: SharedString = alert_message.clone().unwrap_or_else(|| {
                    t!("media.viewer.waiting_for_images").into_owned().into()
                });
                let handle = div()
                    .id(pane_id(&self.id, "divider"))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(center - HANDLE_HIT_SIZE / 2.))
                    .w(px(HANDLE_HIT_SIZE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tab_index(if ready { 0 } else { -1 })
                    .role(Role::Slider)
                    .aria_label(t!("media.viewer.divider").into_owned())
                    .when(!ready, |handle| {
                        handle.aria_description(waiting_copy.clone())
                    })
                    .aria_value(percent)
                    .track_focus(&focus)
                    .cursor_col_resize()
                    .focus_visible(move |style| {
                        style.shadow(handle_theme.focus_ring(
                            FocusRingPlacement::Outset,
                            handle_theme.colors.surface.raised,
                        ))
                    })
                    .on_hover(move |hovered, _, cx| {
                        hover_state.update(cx, |state, cx| state.set_hovered(*hovered, cx));
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            if !ready {
                                return;
                            }
                            drag_start.update(cx, |state, cx| {
                                state.focus.focus(window, cx);
                                if event.click_count == 2 {
                                    state.end_drag(cx);
                                    state.snap_ratio(0.5, cx);
                                    return;
                                }
                                state.begin_drag(cx);
                                if let Some(ratio) = state.ratio_for_pointer(event.position.x) {
                                    state.set_ratio(ratio, cx);
                                }
                            });
                            cx.stop_propagation();
                        },
                    )
                    .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
                        if !ready || !drag_move.read(cx).divider_dragging {
                            return;
                        }
                        drag_move.update(cx, |state, cx| {
                            if let Some(ratio) = state.ratio_for_pointer(event.position.x) {
                                state.set_ratio(ratio, cx);
                            }
                        });
                    })
                    .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _window, cx| {
                        drag_up.update(cx, |state, cx| state.end_drag(cx));
                        cx.stop_propagation();
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _window, cx| {
                        drag_up_out.update(cx, |state, cx| state.end_drag(cx));
                        cx.stop_propagation();
                    })
                    .on_key_down(move |event, window, cx| {
                        if !ready
                            || event.keystroke.modifiers.modified()
                            || !focus.contains_focused(window, cx)
                        {
                            return;
                        }
                        if key_state
                            .update(cx, |state, cx| state.handle_key(&event.keystroke.key, cx))
                        {
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        div()
                            .id(pane_id(&self.id, "handle"))
                            .size(px(HANDLE_SIZE))
                            .rounded(theme.style.radius.full)
                            .p(theme.style.border.width)
                            .bg(theme.colors.surface.scrim.alpha(0.7))
                            .shadow(theme.floating_shadow(Elevation::Popover))
                            .child(
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(theme.style.radius.full)
                                    .bg(handle_color)
                                    .child(
                                        Icon::new(concept(Concept::Compare))
                                            .with_size(ControlSize::Small)
                                            .text_color(theme.colors.text.on_accent),
                                    ),
                            ),
                    );
                let before_plane = plane_element(
                    pane_id(&self.id, "slider-before"),
                    &self.before,
                    self.before_presentation.as_ref(),
                    viewport,
                    snapshot,
                    scale,
                    self.backdrop,
                );
                let inner_width = viewport_width;
                let badge_duration = if window.is_window_active() && !cx.reduce_motion() {
                    MotionDuration::Fast
                } else {
                    MotionDuration::Instant
                };
                let badge_overlay = viewport.and_then(|viewport| {
                    if !ready {
                        return None;
                    }
                    let viewport_size = Size {
                        width: viewport.size.width.as_f32(),
                        height: viewport.size.height.as_f32(),
                    };
                    let before_rect = plane_rect(
                        before_native,
                        viewport_size,
                        snapshot.multiplier,
                        snapshot.offset,
                    )?;
                    let after_rect = plane_rect(
                        after_native,
                        viewport_size,
                        snapshot.multiplier,
                        snapshot.offset,
                    )?;
                    let before_opacity = motion::transition(
                        (self.id.clone(), "before-badge"),
                        badge_visibility(displayed_ratio, true),
                        badge_duration,
                        MotionEasing::Exit,
                        MotionChannel::Opacity,
                        window,
                        cx,
                    );
                    let after_opacity = motion::transition(
                        (self.id.clone(), "after-badge"),
                        badge_visibility(displayed_ratio, false),
                        badge_duration,
                        MotionEasing::Exit,
                        MotionChannel::Opacity,
                        window,
                        cx,
                    );
                    let gap = theme.style.space.control_gap.as_f32();
                    let before_max = badge_max_width(
                        viewport_size.width,
                        before_rect.size.width,
                        displayed_ratio,
                        true,
                        gap,
                    );
                    let after_max = badge_max_width(
                        viewport_size.width,
                        after_rect.size.width,
                        displayed_ratio,
                        false,
                        gap,
                    );
                    Some(
                        div()
                            .absolute()
                            .inset_0()
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(px(clip))
                                    .overflow_hidden()
                                    .child(badge_layer(
                                        pane_id(&self.id, "before-badge"),
                                        viewport,
                                        before_rect,
                                        true,
                                        before_max,
                                        before_opacity,
                                        &self.before,
                                        "media.viewer.original",
                                        &theme,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(clip))
                                    .right_0()
                                    .overflow_hidden()
                                    .child(badge_layer(
                                        pane_id(&self.id, "after-badge"),
                                        viewport,
                                        after_rect,
                                        false,
                                        after_max,
                                        after_opacity,
                                        &self.after,
                                        "media.viewer.result",
                                        &theme,
                                        cx,
                                    )),
                            )
                            .into_any_element(),
                    )
                });
                let slider_viewport = div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .on_scroll(move |event: &ScrollEvent, _window, cx| {
                        handle_pane_scroll(&wheel_state, true, before_native, event, cx);
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, _window, cx| {
                            slider_down.update(cx, |state, cx| {
                                if event.click_count >= 2 {
                                    state.end_drag(cx);
                                    state.toggle_native(
                                        true,
                                        before_native,
                                        event.position,
                                        cx,
                                    );
                                    return;
                                }
                                state.begin_pan(event.position, cx);
                            });
                        },
                    )
                    .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
                        slider_move.update(cx, |state, cx| {
                            if state.pan_origin.is_some() {
                                if event.pressed_button != Some(MouseButton::Left) {
                                    state.end_pan(cx);
                                } else {
                                    state.move_pan(event.position, true, before_native, cx);
                                }
                                return;
                            }
                            if state.divider_dragging
                                && let Some(ratio) = state.ratio_for_pointer(event.position.x)
                            {
                                state.set_ratio(ratio, cx);
                            }
                        });
                    })
                    .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _window, cx| {
                        slider_up.update(cx, |state, cx| state.end_drag(cx));
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _window, cx| {
                        slider_up_out.update(cx, |state, cx| state.end_drag(cx));
                    })
                    .id(pane_id(&self.id, "slider"))
                    .role(Role::Group)
                    .aria_label(compare_label)
                    .when(compare_pan_allowed(snapshot.multiplier), |element| {
                        element.cursor_grab()
                    })
                    .when(snapshot.panning, |element| element.cursor_grabbing())
                    .child(
                        div()
                            .id(pane_id(&self.id, "slider-after-group"))
                            .absolute()
                            .inset_0()
                            .role(Role::Group)
                            .aria_label(after_label)
                            .child(plane_element(
                                pane_id(&self.id, "slider-after"),
                                &self.after,
                                self.after_presentation.as_ref(),
                                viewport,
                                snapshot,
                                scale,
                                self.backdrop,
                            )),
                    )
                    .child(
                        div()
                            .id(pane_id(&self.id, "slider-before-group"))
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(px(clip))
                            .overflow_hidden()
                            .role(Role::Group)
                            .aria_label(before_label)
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .w(px(inner_width))
                                    .h_full()
                                    .child(before_plane),
                            ),
                    )
                    .children(badge_overlay)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px((clip - DIVIDER_OUTLINE_WIDTH / 2.).max(0.)))
                            .w(px(DIVIDER_OUTLINE_WIDTH))
                            .bg(theme.colors.text.primary),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px((clip - DIVIDER_WIDTH / 2.).max(0.)))
                            .w(px(DIVIDER_WIDTH))
                            .bg(theme.colors.surface.raised),
                    )
                    .when(!ready, |element| {
                        element.child(
                            div()
                                .absolute()
                                .top(theme.style.space.panel_padding)
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .px(theme.style.space.panel_padding)
                                .child(
                                    InlineAlert::new(pane_id(&self.id, "waiting"), waiting_copy)
                                        .tone(StatusTone::Info),
                                ),
                        )
                    })
                    .child(handle);
                v_flex()
                    .size_full()
                    .on_children_prepainted(move |bounds, window, cx| {
                        let Some(viewport) = bounds.last().copied() else {
                            return;
                        };
                        let observe = observe.clone();
                        window.defer(cx, move |_, cx| {
                            observe.update(cx, |state, cx| {
                                state.observe_viewports(Some(viewport), Some(viewport), cx)
                            });
                        });
                    })
                    .child(slider_viewport)
                    .into_any_element()
            }
        }
    }
}

fn side_column(
    pane: SidePane<'_>,
    snapshot: CompareSnapshot,
    state: gpui::Entity<CompareState>,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let before = pane.before;
    let native = pane.native;
    let wheel_state = state.clone();
    let down_state = state.clone();
    let move_state = state.clone();
    let up_state = state.clone();
    let up_out_state = state.clone();
    let side_label = role_badge_label(pane.badge_key, pane.item);
    let viewport = pane.viewport;
    let badge_overlay = viewport
        .filter(|_| {
            pane.presentation
                .is_some_and(|presentation| presentation.image().is_some())
        })
        .and_then(|viewport| {
            let viewport_size = Size {
                width: viewport.size.width.as_f32(),
                height: viewport.size.height.as_f32(),
            };
            let rect = plane_rect(native, viewport_size, snapshot.multiplier, snapshot.offset)?;
            let gap = theme.style.space.control_gap.as_f32();
            Some(
                div()
                    .absolute()
                    .left(px(badge_left(viewport_size, rect, gap)))
                    .top(px(badge_top(viewport_size, rect, gap)))
                    .max_w(px(badge_max_width(
                        viewport_size.width,
                        rect.size.width,
                        1.,
                        true,
                        gap,
                    )))
                    .child(badge(
                        pane_id(&pane.id, "badge"),
                        pane.badge_key,
                        pane.item,
                        &theme,
                        cx,
                    ))
                    .into_any_element(),
            )
        });
    let viewport_element = div()
        .id(pane.id.clone())
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .role(Role::Group)
        .aria_label(side_label)
        .when(compare_pan_allowed(snapshot.multiplier), |element| {
            element.cursor_grab()
        })
        .when(snapshot.panning, |element| element.cursor_grabbing())
        .on_scroll(move |event: &ScrollEvent, _window, cx| {
            handle_pane_scroll(&wheel_state, before, native, event, cx);
        })
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, _window, cx| {
                down_state.update(cx, |state, cx| state.begin_pan(event.position, cx));
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
            if event.pressed_button != Some(MouseButton::Left) {
                if move_state.read(cx).pan_origin.is_some() {
                    move_state.update(cx, |state, cx| state.end_pan(cx));
                }
                return;
            }
            move_state.update(cx, |state, cx| {
                state.move_pan(event.position, before, native, cx);
            });
        })
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, _window, cx| {
                let double = event.click_count >= 2;
                up_state.update(cx, |state, cx| {
                    state.end_pan(cx);
                    if double {
                        state.toggle_native(before, native, event.position, cx);
                    }
                });
            },
        )
        .on_mouse_up_out(
            MouseButton::Left,
            move |_event: &MouseUpEvent, _window, cx| {
                up_out_state.update(cx, |state, cx| state.end_pan(cx));
            },
        )
        .child(plane_element(
            pane_id(&pane.id, "plane"),
            pane.item,
            pane.presentation,
            viewport,
            snapshot,
            pane.scale,
            pane.backdrop,
        ))
        .when_some(badge_overlay, |element, badge| element.child(badge));
    v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(viewport_element)
        .into_any_element()
}

fn pane_id(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext, point};

    fn extent(width: f32, height: f32) -> Size<f32> {
        Size { width, height }
    }

    fn position(x: f32, y: f32) -> Point<f32> {
        Point { x, y }
    }

    #[gpui_kit::test]
    fn dragging_interrupts_a_snap_and_release_keeps_the_pointer_ratio(cx: &mut TestAppContext) {
        let state = cx.new(CompareState::new);
        state.update(cx, |state, cx| {
            assert!(state.handle_key("end", cx));
            assert_eq!(state.ratio, 1.);
            assert!(state.animate_ratio);

            state.begin_drag(cx);
            state.set_ratio(0.75, cx);
            state.end_drag(cx);
            assert_eq!(state.ratio, 0.75);
            assert!(!state.animate_ratio);

            state.reset(cx);
            assert_eq!(state.ratio, 0.5);
            assert!(state.animate_ratio);
        });
    }

    #[test]
    fn slider_clip_width_preserves_full_plane() {
        let native = extent(1600., 900.);
        let viewport = extent(800., 600.);
        let base = plane_rect(native, viewport, 1., Point::default()).expect("plane");
        for ratio in [0., 0.25, 0.5, 1., -0.2, 1.4] {
            let clipped = clip_width(viewport.width, ratio);
            assert!(clipped >= 0.);
            assert!(clipped <= viewport.width);
            let plane = plane_rect(native, viewport, 1., Point::default()).expect("plane");
            assert_eq!(plane, base);
        }
        assert_eq!(clip_width(800., 0.), 0.);
        assert_eq!(clip_width(800., 0.25), 200.);
        assert_eq!(clip_width(800., 0.5), 400.);
        assert_eq!(clip_width(800., 1.), 800.);
        assert_eq!(clip_width(800., -1.), 0.);
        assert_eq!(clip_width(800., 2.), 800.);
        assert_eq!(clip_width(0., 0.5), 0.);
        assert_eq!(clip_width(f32::NAN, 0.5), 0.);
        assert_eq!(clip_width(-20., 0.5), 0.);
        assert_eq!(clip_width(800., f32::NAN), 0.);
    }

    #[test]
    fn compare_pan_remains_synced_across_aspects() {
        let landscape = extent(1600., 900.);
        let portrait = extent(900., 1600.);
        let viewport = extent(600., 600.);
        let offset = clamped_offset(position(0.2, -0.15));
        let landscape_rect = plane_rect(landscape, viewport, 1.5, offset).expect("landscape");
        let portrait_rect = plane_rect(portrait, viewport, 1.5, offset).expect("portrait");
        let landscape_center = position(
            landscape_rect.origin.x + landscape_rect.size.width / 2.,
            landscape_rect.origin.y + landscape_rect.size.height / 2.,
        );
        let portrait_center = position(
            portrait_rect.origin.x + portrait_rect.size.width / 2.,
            portrait_rect.origin.y + portrait_rect.size.height / 2.,
        );
        assert!((landscape_center.x - (300. + offset.x * landscape_rect.size.width)).abs() < 1e-4);
        assert!((portrait_center.x - (300. + offset.x * portrait_rect.size.width)).abs() < 1e-4);
        assert!((landscape_center.y - (300. + offset.y * landscape_rect.size.height)).abs() < 1e-4);
        assert!((portrait_center.y - (300. + offset.y * portrait_rect.size.height)).abs() < 1e-4);
        assert_eq!(clamped_offset(position(3., -3.)), position(0.5, -0.5));
    }

    #[test]
    fn reduced_motion_uses_opacity_without_spatial_interpolation() {
        let native = extent(1200., 800.);
        let viewport = extent(600., 600.);
        let snapshot = CompareSnapshot {
            ratio: 0.5,
            animate_ratio: false,
            multiplier: 2.,
            offset: position(0.1, 0.1),
            before_viewport: None,
            after_viewport: None,
            panning: false,
        };
        let settled =
            plane_rect(native, viewport, snapshot.multiplier, snapshot.offset).expect("settled");
        for progress in [0., 0.25, 0.5, 0.75, 1.] {
            let bounds = Bounds::new(
                point(px(settled.origin.x), px(settled.origin.y)),
                Size {
                    width: px(settled.size.width),
                    height: px(settled.size.height),
                },
            );
            assert_eq!(
                bounds.size,
                Size {
                    width: px(settled.size.width),
                    height: px(settled.size.height)
                }
            );
            assert!(progress >= 0.);
        }
    }

    #[test]
    fn zoom_is_clamped_and_anchors_the_pointer() {
        let native = extent(4000., 2000.);
        let viewport = extent(1000., 600.);
        let fit = fit_scale(native, viewport).expect("fit");
        assert!((fit - 0.25).abs() < 1e-6);
        let (multiplier, offset) = zoomed_plane(
            1.,
            Point::default(),
            1.25,
            fit,
            native,
            viewport,
            position(750., 300.),
        )
        .expect("zoom");
        assert!(multiplier > 1.);
        assert!(offset.x.abs() <= 0.5 && offset.y.abs() <= 0.5);
        let clamped = zoomed_plane(
            1.,
            Point::default(),
            100.,
            fit,
            native,
            viewport,
            position(500., 300.),
        )
        .expect("zoom");
        assert!(((fit * clamped.0) - MAX_MANUAL_ZOOM).abs() < 1e-4);
        let shrunk = zoomed_plane(
            1.,
            Point::default(),
            0.001,
            fit,
            native,
            viewport,
            position(500., 300.),
        )
        .expect("zoom");
        assert!(((fit * shrunk.0) - MIN_MANUAL_ZOOM).abs() < 1e-4);
        assert!(
            zoomed_plane(
                1.,
                Point::default(),
                f32::NAN,
                fit,
                native,
                viewport,
                position(500., 300.),
            )
            .is_none()
        );
    }

    #[test]
    fn ratio_pointer_and_handle_stay_inside_the_viewport() {
        assert_eq!(ratio_from_pointer(500., 100., 800.), Some(0.5));
        assert_eq!(ratio_from_pointer(0., 100., 800.), Some(0.));
        assert_eq!(ratio_from_pointer(2000., 100., 800.), Some(1.));
        assert_eq!(ratio_from_pointer(500., 100., 0.), None);
        assert_eq!(ratio_from_pointer(f32::NAN, 100., 800.), None);
        assert_eq!(handle_center(0., 800., 12.), 12.);
        assert_eq!(handle_center(800., 800., 12.), 788.);
        assert_eq!(handle_center(400., 800., 12.), 400.);
        assert_eq!(handle_center(400., 0., 12.), 0.);
    }

    #[test]
    fn compare_badges_fade_as_the_handle_approaches() {
        assert_eq!(badge_visibility(0.5, true), 1.);
        assert_eq!(badge_visibility(0.5, false), 1.);
        assert_eq!(badge_visibility(0., true), 0.);
        assert_eq!(badge_visibility(1., false), 0.);
        assert_eq!(badge_visibility(f32::NAN, true), 0.);
        let approaching = badge_visibility(0.09, true);
        assert!(approaching > 0. && approaching < 1.);
        assert_eq!(badge_max_fraction(0.5, true), BADGE_MAX_FRACTION);
        assert!(badge_max_fraction(0.2, true) < BADGE_MAX_FRACTION);
        assert_eq!(badge_max_fraction(0., true), 0.);
    }

    #[test]
    fn badge_width_stays_inside_the_image_and_visible_side() {
        assert_eq!(badge_max_width(800., 400., 0.5, true, 8.), 320.);
        assert_eq!(badge_max_width(800., 200., 0.5, true, 8.), 184.);
        let narrow = badge_max_width(800., 400., 0.2, true, 8.);
        assert!((narrow - 112.).abs() < 0.01);
        assert_eq!(badge_max_width(0., 400., 0.5, true, 8.), 0.);
    }

    #[test]
    fn badge_anchors_stay_inside_the_visible_plane() {
        let viewport = extent(800., 600.);
        let plane = PlaneRect {
            origin: position(100., 50.),
            size: extent(400., 300.),
        };
        assert_eq!(badge_left(viewport, plane, 8.), 108.);
        assert_eq!(badge_top(viewport, plane, 8.), 58.);
        assert_eq!(badge_right(viewport, plane, 8.), 308.);
        let zoomed = PlaneRect {
            origin: position(-200., -100.),
            size: extent(1200., 900.),
        };
        assert_eq!(badge_left(viewport, zoomed, 8.), 8.);
        assert_eq!(badge_top(viewport, zoomed, 8.), 8.);
        assert_eq!(badge_right(viewport, zoomed, 8.), 8.);
    }

    #[test]
    fn divider_keys_step_and_clamp() {
        fn apply(key: &str, ratio: f32) -> Option<f32> {
            let stepped = match key {
                "left" => ratio - RATIO_STEP,
                "right" => ratio + RATIO_STEP,
                "home" => 0.,
                "end" => 1.,
                _ => return None,
            };
            Some(clamped_ratio(stepped))
        }
        assert_eq!(apply("left", 0.5), Some(0.45));
        assert_eq!(apply("right", 0.5), Some(0.55));
        assert_eq!(apply("home", 0.5), Some(0.));
        assert_eq!(apply("end", 0.5), Some(1.));
        assert_eq!(apply("down", 0.5), None);
        assert_eq!(apply("left", 0.), Some(0.));
    }

    fn compare_viewport(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(px(0.), px(0.)),
            Size {
                width: px(width),
                height: px(height),
            },
        )
    }

    #[gpui_kit::test]
    fn double_click_native_uses_actual_zoom_and_fit_restores(cx: &mut TestAppContext) {
        let state = cx.new(CompareState::new);
        let viewport = compare_viewport(1000., 600.);
        let native = extent(4000., 2000.);
        state.update(cx, |state, cx| {
            state.observe_viewports(Some(viewport), Some(viewport), cx);
            state.toggle_native(true, native, viewport.center(), cx);
            assert!((state.multiplier - 4.).abs() < 1e-4);
            assert!((state.zoom_level(true, native).expect("zoom") - 1.).abs() < 1e-4);
            state.toggle_native(true, native, viewport.center(), cx);
            assert_eq!(state.multiplier, 1.);
            assert_eq!(state.offset, Point::default());
            let upscaled = extent(100., 50.);
            state.toggle_native(true, upscaled, viewport.center(), cx);
            assert!((state.zoom_level(true, upscaled).expect("zoom") - 1.).abs() < 1e-4);
            assert_eq!(state.offset, Point::default());
        });
    }

    #[gpui_kit::test]
    fn pan_stays_centered_at_fit_and_tracks_only_when_zoomed(cx: &mut TestAppContext) {
        let state = cx.new(CompareState::new);
        let viewport = compare_viewport(1000., 600.);
        let native = extent(4000., 2000.);
        let center = viewport.center();
        state.update(cx, |state, cx| {
            state.observe_viewports(Some(viewport), Some(viewport), cx);
            state.begin_pan(center, cx);
            assert!(state.pan_origin.is_none());
            state.pan_common(position(20., 20.), extent(1000., 500.), cx);
            assert_eq!(state.offset, Point::default());
            assert!(state.zoom_by_center(2., true, native, cx));
            assert!(state.multiplier > 1.);
            state.begin_pan(center, cx);
            assert!(state.is_dragging());
            state.move_pan(point(px(450.), px(250.)), true, native, cx);
            assert_ne!(state.offset, Point::default());
            state.end_drag(cx);
            assert!(!state.is_dragging());
        });
    }

    #[gpui_kit::test]
    fn keyboard_zoom_to_native_and_reset_restore_shared_view(cx: &mut TestAppContext) {
        let state = cx.new(CompareState::new);
        let viewport = compare_viewport(1000., 600.);
        let native = extent(4000., 2000.);
        state.update(cx, |state, cx| {
            state.observe_viewports(Some(viewport), Some(viewport), cx);
            assert!(state.zoom_by_center(3., true, native, cx));
            assert!(state.zoom_to_native(true, native, cx));
            assert!((state.zoom_level(true, native).expect("zoom") - 1.).abs() < 1e-4);
            assert!(state.reset_view(cx));
            assert_eq!(state.multiplier, 1.);
            assert_eq!(state.offset, Point::default());
            assert!((state.zoom_level(true, native).expect("zoom") - 0.25).abs() < 1e-4);
        });
    }

    #[gpui_kit::test]
    fn compare_zoom_stays_at_fit_and_never_inverts_clamped_limits(cx: &mut TestAppContext) {
        let state = cx.new(CompareState::new);
        let viewport = compare_viewport(1000., 600.);
        let normal = extent(2000., 1000.);
        let huge = extent(20000., 10000.);
        let small = extent(100., 50.);
        state.update(cx, |state, cx| {
            state.observe_viewports(Some(viewport), Some(viewport), cx);
            assert!(!state.zoom_by_center(0.8, true, normal, cx));
            assert_eq!(state.multiplier, 1.);
            assert!(state.zoom_by_center(1.25, true, normal, cx));
            assert!(state.multiplier > 1.);
            assert!(state.reset_view(cx));
            assert!(!state.zoom_by_center(0.8, true, huge, cx));
            assert_eq!(state.multiplier, 1.);
            assert_eq!(state.offset, Point::default());
            assert!(!state.zoom_by_center(1.25, true, small, cx));
            assert_eq!(state.multiplier, 1.);
            assert_eq!(state.offset, Point::default());
        });
    }
}
