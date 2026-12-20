use crate::contracts::{GraphConfig, Point, Rect, Size, Viewport};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomRange {
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ViewportInsets {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl ViewportInsets {
    pub(crate) fn new(left: f32, right: f32) -> Self {
        Self::full(left, 0.0, right, 0.0)
    }

    pub(crate) fn full(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left: sanitize_inset(left),
            top: sanitize_inset(top),
            right: sanitize_inset(right),
            bottom: sanitize_inset(bottom),
        }
    }

    pub(crate) fn plus(self, other: Self) -> Self {
        Self::full(
            self.left + other.left,
            self.top + other.top,
            self.right + other.right,
            self.bottom + other.bottom,
        )
    }

    fn clamped(self, view: Size) -> (f32, f32, f32, f32) {
        let width = if view.width.is_finite() {
            view.width.max(0.0)
        } else {
            0.0
        };
        let height = if view.height.is_finite() {
            view.height.max(0.0)
        } else {
            0.0
        };
        let left = self.left.min(width).max(0.0);
        let right = self.right.min((width - left).max(0.0)).max(0.0);
        let top = self.top.min(height).max(0.0);
        let bottom = self.bottom.min((height - top).max(0.0)).max(0.0);
        (left, top, right, bottom)
    }

    pub(crate) fn visible_width(self, view_width: f32) -> f32 {
        let width = if view_width.is_finite() {
            view_width.max(0.0)
        } else {
            0.0
        };
        let left = self.left.min(width).max(0.0);
        let right = self.right.min((width - left).max(0.0)).max(0.0);
        (width - left - right).max(0.0)
    }

    pub(crate) fn visible_height(self, view_height: f32) -> f32 {
        let height = if view_height.is_finite() {
            view_height.max(0.0)
        } else {
            0.0
        };
        let top = self.top.min(height).max(0.0);
        let bottom = self.bottom.min((height - top).max(0.0)).max(0.0);
        (height - top - bottom).max(0.0)
    }

    pub(crate) fn visible_center(self, view: Size) -> Point {
        let width = if view.width.is_finite() {
            view.width.max(0.0)
        } else {
            0.0
        };
        let height = if view.height.is_finite() {
            view.height.max(0.0)
        } else {
            0.0
        };
        let (left, top, right, bottom) = self.clamped(view);
        Point::new(
            left + (width - left - right).max(0.0) / 2.0,
            top + (height - top - bottom).max(0.0) / 2.0,
        )
    }

    pub(crate) fn visible_world(self, viewport: Viewport, view: Size) -> Rect {
        let width = if view.width.is_finite() {
            view.width.max(0.0)
        } else {
            0.0
        };
        let height = if view.height.is_finite() {
            view.height.max(0.0)
        } else {
            0.0
        };
        let (left, top, right, bottom) = self.clamped(view);
        Rect::from_corners(
            screen_to_world(viewport, Point::new(left, top)),
            screen_to_world(
                viewport,
                Point::new((width - right).max(left), (height - bottom).max(top)),
            ),
        )
    }
}

fn sanitize_inset(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigIssue {
    ZoomRange,
    Snap,
    ConnectionRadius,
    Viewport,
}

pub(crate) fn sanitize_config(config: &GraphConfig) -> (GraphConfig, Vec<ConfigIssue>) {
    let mut sanitized = config.clone();
    let mut issues = Vec::new();
    let zoom_range_valid = config.min_zoom.is_finite()
        && config.max_zoom.is_finite()
        && config.min_zoom > 0.0
        && config.min_zoom <= config.max_zoom;
    if !zoom_range_valid {
        sanitized.min_zoom = 0.2;
        sanitized.max_zoom = 8.0;
        issues.push(ConfigIssue::ZoomRange);
    }
    if let Some(snap) = config.snap
        && (!snap.is_finite() || snap <= 0.0)
    {
        sanitized.snap = None;
        issues.push(ConfigIssue::Snap);
    }
    if !config.connection_radius.is_finite() || config.connection_radius < 0.0 {
        sanitized.connection_radius = 0.0;
        issues.push(ConfigIssue::ConnectionRadius);
    }
    (sanitized, issues)
}

pub(crate) fn sanitize_viewport(
    viewport: Viewport,
    range: ZoomRange,
) -> (Viewport, Option<ConfigIssue>) {
    let mut issue = false;
    let mut zoom = viewport.zoom;
    if !zoom.is_finite() || zoom <= 0.0 {
        zoom = 1.0;
        issue = true;
    }
    let zoom = range.clamp(zoom);
    if zoom != viewport.zoom {
        issue = true;
    }
    let mut offset = viewport.offset;
    if !offset.x.is_finite() {
        offset.x = 0.0;
        issue = true;
    }
    if !offset.y.is_finite() {
        offset.y = 0.0;
        issue = true;
    }
    (
        Viewport { offset, zoom },
        if issue {
            Some(ConfigIssue::Viewport)
        } else {
            None
        },
    )
}

impl ZoomRange {
    pub(crate) fn from_config(config: &GraphConfig) -> ZoomRange {
        if config.min_zoom.is_finite()
            && config.max_zoom.is_finite()
            && config.min_zoom > 0.0
            && config.min_zoom <= config.max_zoom
        {
            ZoomRange {
                min: config.min_zoom,
                max: config.max_zoom,
            }
        } else {
            ZoomRange { min: 0.2, max: 8.0 }
        }
    }

    pub(crate) fn clamp(self, zoom: f32) -> f32 {
        if zoom.is_nan() {
            self.min
        } else {
            zoom.clamp(self.min, self.max)
        }
    }

    pub(crate) fn with_max_zoom(self, max_zoom: f32) -> ZoomRange {
        if !max_zoom.is_finite() || max_zoom <= 0.0 {
            return self;
        }
        ZoomRange {
            min: self.min,
            max: max_zoom.min(self.max).max(self.min),
        }
    }
}

pub(crate) fn world_to_screen(viewport: Viewport, world: Point) -> Point {
    Point::new(
        world.x * viewport.zoom + viewport.offset.x,
        world.y * viewport.zoom + viewport.offset.y,
    )
}

pub(crate) fn screen_to_world(viewport: Viewport, screen: Point) -> Point {
    Point::new(
        (screen.x - viewport.offset.x) / viewport.zoom,
        (screen.y - viewport.offset.y) / viewport.zoom,
    )
}

pub(crate) fn pan_by(viewport: Viewport, delta: Point) -> Viewport {
    Viewport {
        offset: Point::new(viewport.offset.x + delta.x, viewport.offset.y + delta.y),
        zoom: viewport.zoom,
    }
}

pub(crate) fn zoom_at(
    viewport: Viewport,
    anchor: Point,
    factor: f32,
    range: ZoomRange,
) -> Viewport {
    if !factor.is_finite() || factor <= 0.0 {
        return viewport;
    }
    if !viewport.zoom.is_finite() || viewport.zoom <= 0.0 {
        return viewport;
    }
    let zoom = range.clamp(viewport.zoom * factor);
    let ratio = zoom / viewport.zoom;
    Viewport {
        offset: Point::new(
            anchor.x - (anchor.x - viewport.offset.x) * ratio,
            anchor.y - (anchor.y - viewport.offset.y) * ratio,
        ),
        zoom,
    }
}

pub(crate) fn visible_world_rect(viewport: Viewport, view: Size, overscan: f32) -> Rect {
    let top_left = screen_to_world(viewport, Point::new(0.0, 0.0));
    let bottom_right = screen_to_world(viewport, Point::new(view.width, view.height));
    Rect::from_corners(top_left, bottom_right).inflate(overscan / viewport.zoom)
}

pub(crate) fn snap_point(point: Point, grid: Option<f32>) -> Point {
    match grid {
        Some(grid) if grid.is_finite() && grid > 0.0 => Point::new(
            grid * (point.x / grid + 0.5).floor(),
            grid * (point.y / grid + 0.5).floor(),
        ),
        _ => point,
    }
}

pub(crate) const DRAG_SNAP_GRID: f32 = 8.0;
pub(crate) const ALIGNMENT_TOLERANCE: f32 = 4.0;

pub(crate) fn snap_for_drag(config_snap: Option<f32>, alt: bool) -> Option<f32> {
    match (config_snap, alt) {
        (Some(grid), false) => Some(grid),
        (Some(_), true) => None,
        (None, false) => None,
        (None, true) => Some(DRAG_SNAP_GRID),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuideAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AlignmentGuide {
    pub(crate) axis: GuideAxis,
    pub(crate) start: Point,
    pub(crate) end: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AlignmentCandidate {
    pub(crate) rect: Rect,
    pub(crate) sequence: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Alignment {
    pub(crate) x: Option<(f32, f32)>,
    pub(crate) y: Option<(f32, f32)>,
}

type AlignmentKey = (f32, u8, u32, u8, u8);
type AlignmentChoice = (AlignmentKey, f32, f32);

fn axis_features(origin: f32, length: f32) -> [f32; 3] {
    [origin, origin + length / 2.0, origin + length]
}

fn axis_alignment(
    moving: [f32; 3],
    stationaries: &[AlignmentCandidate],
    vertical: bool,
) -> Option<(f32, f32)> {
    let mut best: Option<AlignmentChoice> = None;
    for candidate in stationaries {
        let (origin, length) = if vertical {
            (candidate.rect.origin.y, candidate.rect.size.height)
        } else {
            (candidate.rect.origin.x, candidate.rect.size.width)
        };
        let stationary = axis_features(origin, length);
        for (moving_index, moving_value) in moving.iter().enumerate() {
            for (target_index, stationary_value) in stationary.iter().enumerate() {
                let difference = *stationary_value - *moving_value;
                if difference.abs() > ALIGNMENT_TOLERANCE + f32::EPSILON {
                    continue;
                }
                let moving_index = moving_index as u8;
                let target_index = target_index as u8;
                let feature_matches = u8::from(moving_index != target_index);
                let key = (
                    difference.abs(),
                    feature_matches,
                    candidate.sequence,
                    moving_index,
                    target_index,
                );
                if best.as_ref().is_none_or(|(best_key, _, _)| key < *best_key) {
                    best = Some((key, difference, *stationary_value));
                }
            }
        }
    }
    best.map(|(_, difference, guide)| (difference, guide))
}

pub(crate) fn alignment_for(moving: Rect, stationaries: &[AlignmentCandidate]) -> Alignment {
    Alignment {
        x: axis_alignment(
            axis_features(moving.origin.x, moving.size.width),
            stationaries,
            false,
        ),
        y: axis_alignment(
            axis_features(moving.origin.y, moving.size.height),
            stationaries,
            true,
        ),
    }
}

pub(crate) fn wheel_zoom_factor(pixel_delta_y: Option<f32>, line_delta_y: Option<f32>) -> f32 {
    if let Some(delta) = pixel_delta_y {
        2f32.powf(delta * 0.002)
    } else if let Some(delta) = line_delta_y {
        2f32.powf(delta * 0.05)
    } else {
        1.0
    }
}

pub(crate) fn pinch_zoom_factor(delta: f32) -> Option<f32> {
    let factor = 1.0 + delta;
    if !factor.is_finite() || factor <= 0.0 {
        None
    } else {
        Some(factor)
    }
}

pub(crate) fn fit_viewport(
    bounds: Rect,
    view: Size,
    padding: f32,
    range: ZoomRange,
    insets: ViewportInsets,
) -> Viewport {
    fit_viewport_with_occluders(bounds, view, padding, range, insets, &[])
}

pub(crate) fn fit_viewport_with_occluders(
    bounds: Rect,
    view: Size,
    padding: f32,
    range: ZoomRange,
    insets: ViewportInsets,
    occluders: &[Rect],
) -> Viewport {
    fit_viewport_with_occluders_and_hide_when_fitted(
        bounds,
        view,
        padding,
        range,
        insets,
        occluders,
        &[],
    )
}

pub(crate) fn fit_viewport_with_occluders_and_hide_when_fitted(
    bounds: Rect,
    view: Size,
    padding: f32,
    range: ZoomRange,
    insets: ViewportInsets,
    occluders: &[Rect],
    hide_when_fitted_occluders: &[Rect],
) -> Viewport {
    let padding = if padding.is_finite() && padding >= 0.0 {
        padding
    } else {
        0.0
    };
    let visible_width = insets.visible_width(view.width);
    let visible_height = insets.visible_height(view.height);
    let pad_x = ((visible_width - visible_width / (1.0 + padding)) * 0.5).floor();
    let pad_y = ((visible_height - visible_height / (1.0 + padding)) * 0.5).floor();
    let available_width = visible_width - pad_x * 2.0;
    let available_height = visible_height - pad_y * 2.0;
    let zoom_x = if bounds.size.width > 0.0 {
        available_width / bounds.size.width
    } else {
        f32::INFINITY
    };
    let zoom_y = if bounds.size.height > 0.0 {
        available_height / bounds.size.height
    } else {
        f32::INFINITY
    };
    let requested_zoom = zoom_x.min(zoom_y);
    let zoom = range.clamp(requested_zoom);
    if requested_zoom < range.min
        && let Some(viewport) = bounded_fit_viewport(
            bounds,
            view,
            zoom,
            insets,
            occluders,
            hide_when_fitted_occluders,
        )
    {
        return viewport;
    }
    let center = bounds.center();
    let view_center = insets.visible_center(view);
    Viewport {
        offset: Point::new(
            view_center.x - center.x * zoom,
            view_center.y - center.y * zoom,
        ),
        zoom,
    }
}

fn bounded_fit_viewport(
    bounds: Rect,
    view: Size,
    zoom: f32,
    insets: ViewportInsets,
    occluders: &[Rect],
    hide_when_fitted_occluders: &[Rect],
) -> Option<Viewport> {
    if !valid_view_size(view) || !valid_rect(bounds) || !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let mut valid_occluders: Vec<Rect> = occluders
        .iter()
        .copied()
        .filter(|occluder| valid_rect(*occluder))
        .collect();
    let valid_hide_when_fitted: Vec<Rect> = hide_when_fitted_occluders
        .iter()
        .copied()
        .filter(|occluder| valid_rect(*occluder))
        .collect();
    if valid_occluders.is_empty() && valid_hide_when_fitted.is_empty() {
        return None;
    }
    let view_rect = Rect::new(Point::new(0.0, 0.0), view);
    let visible = inset_rect(view_rect, insets, 0.0);
    let target_width = bounds.size.width * zoom;
    let target_height = bounds.size.height * zoom;
    if target_width <= visible.size.width + f32::EPSILON
        && target_height <= visible.size.height + f32::EPSILON
    {
        return None;
    }
    let available_insets = ViewportInsets::full(insets.left, 0.0, insets.right, insets.bottom);
    let safe = inset_rect(view_rect, available_insets, 0.0);
    if safe.size.width <= 0.0 || safe.size.height <= 0.0 {
        return None;
    }
    let hard_best = best_free_rect(
        &free_rectangles(safe, &valid_occluders),
        target_width,
        target_height,
    );
    let full_fit = hard_best.filter(|rect| {
        rect.size.width + f32::EPSILON >= target_width
            && rect.size.height + f32::EPSILON >= target_height
    });
    let rect = if let Some(rect) = full_fit {
        rect
    } else if valid_hide_when_fitted.is_empty() {
        hard_best?
    } else {
        valid_occluders.extend_from_slice(&valid_hide_when_fitted);
        best_free_rect(
            &free_rectangles(safe, &valid_occluders),
            target_width,
            target_height,
        )?
    };
    let center = rect.center();
    let bounds_center = bounds.center();
    Some(Viewport {
        offset: Point::new(
            center.x - bounds_center.x * zoom,
            center.y - bounds_center.y * zoom,
        ),
        zoom,
    })
}

fn best_free_rect(free: &[Rect], target_width: f32, target_height: f32) -> Option<Rect> {
    let mut best: Option<(f32, f32, Rect)> = None;
    for rect in free {
        let fits = rect.size.width + f32::EPSILON >= target_width
            && rect.size.height + f32::EPSILON >= target_height;
        let fit_x = if target_width > 0.0 {
            rect.size.width / target_width
        } else {
            f32::INFINITY
        };
        let fit_y = if target_height > 0.0 {
            rect.size.height / target_height
        } else {
            f32::INFINITY
        };
        let scale = if fits {
            1.0
        } else {
            fit_x.min(fit_y).min(1.0)
        };
        let area = rect.size.width * rect.size.height;
        if best.as_ref().is_none_or(|(best_scale, best_area, _)| {
            scale > *best_scale + f32::EPSILON
                || ((scale - *best_scale).abs() <= f32::EPSILON
                    && area > *best_area + f32::EPSILON)
        }) {
            best = Some((scale, area, *rect));
        }
    }
    best.map(|(_, _, rect)| rect)
}

pub(crate) fn center_viewport(
    center: Point,
    zoom: f32,
    view: Size,
    range: ZoomRange,
    insets: ViewportInsets,
) -> Viewport {
    let zoom = range.clamp(zoom);
    let view_center = insets.visible_center(view);
    Viewport {
        offset: Point::new(
            view_center.x - center.x * zoom,
            view_center.y - center.y * zoom,
        ),
        zoom,
    }
}

const REVEAL_CLEARANCE_PX: f32 = 6.0;

#[cfg(test)]
pub(crate) fn reveal_viewport(
    target: Rect,
    from: Viewport,
    view: Size,
    range: ZoomRange,
    insets: ViewportInsets,
    margin: f32,
    occluders: &[Rect],
) -> Viewport {
    reveal_viewport_with_required(target, target, from, view, range, insets, margin, occluders)
}

pub(crate) fn reveal_viewport_with_required(
    preferred: Rect,
    required: Rect,
    from: Viewport,
    view: Size,
    range: ZoomRange,
    insets: ViewportInsets,
    margin: f32,
    occluders: &[Rect],
) -> Viewport {
    if !valid_view_size(view)
        || !valid_rect(required)
        || !from.zoom.is_finite()
        || from.zoom <= 0.0
        || !from.offset.x.is_finite()
        || !from.offset.y.is_finite()
    {
        return from;
    }
    let preferred = if valid_rect(preferred) {
        preferred
    } else {
        required
    };
    let margin = if margin.is_finite() { margin.max(0.0) } else { 0.0 };
    let padding = margin + REVEAL_CLEARANCE_PX;
    let safe = inset_rect(Rect::new(Point::new(0.0, 0.0), view), insets, padding);
    if safe.size.width <= 0.0 || safe.size.height <= 0.0 {
        return from;
    }
    let inflated: Vec<Rect> = occluders
        .iter()
        .filter(|occluder| valid_rect(**occluder))
        .map(|occluder| occluder.inflate(padding))
        .collect();
    let free = free_rectangles(safe, &inflated);
    if free.is_empty() {
        return fit_viewport(required, view, 0.0, range.with_max_zoom(from.zoom), insets);
    }
    if let Some(viewport) = pan_target_within_free(preferred, from, &free) {
        return viewport;
    }
    if preferred != required
        && let Some(viewport) = pan_target_within_free(required, from, &free)
    {
        return viewport;
    }
    zoom_out_to_fit(required, from, range, &free)
}

fn pan_target_within_free(target: Rect, from: Viewport, free: &[Rect]) -> Option<Viewport> {
    let current = world_to_screen(from, target.origin);
    let target_width = target.size.width * from.zoom;
    let target_height = target.size.height * from.zoom;
    let mut pan: Option<(f32, Point)> = None;
    for rect in free {
        if rect.size.width < target_width || rect.size.height < target_height {
            continue;
        }
        let max_x = rect.right() - target_width;
        let max_y = rect.bottom() - target_height;
        let placed_x = current.x.clamp(rect.origin.x, max_x);
        let placed_y = current.y.clamp(rect.origin.y, max_y);
        let dx = placed_x - current.x;
        let dy = placed_y - current.y;
        let distance = dx * dx + dy * dy;
        if pan.is_none_or(|(best, _)| distance < best) {
            pan = Some((distance, Point::new(placed_x, placed_y)));
        }
    }
    let (_, placed) = pan?;
    let dx = placed.x - current.x;
    let dy = placed.y - current.y;
    if dx.abs() <= f32::EPSILON && dy.abs() <= f32::EPSILON {
        return Some(from);
    }
    Some(Viewport {
        offset: Point::new(from.offset.x + dx, from.offset.y + dy),
        zoom: from.zoom,
    })
}

fn zoom_out_to_fit(target: Rect, from: Viewport, range: ZoomRange, free: &[Rect]) -> Viewport {
    let capped = range.with_max_zoom(from.zoom);
    let mut best: Option<(f32, f32, Viewport)> = None;
    for rect in free {
        let fit_x = if target.size.width > 0.0 {
            rect.size.width / target.size.width
        } else {
            f32::INFINITY
        };
        let fit_y = if target.size.height > 0.0 {
            rect.size.height / target.size.height
        } else {
            f32::INFINITY
        };
        let zoom = capped.clamp(fit_x.min(fit_y));
        let center = rect.center();
        let viewport = Viewport {
            offset: Point::new(
                center.x - target.center().x * zoom,
                center.y - target.center().y * zoom,
            ),
            zoom,
        };
        let area = rect.size.width * rect.size.height;
        if best
            .as_ref()
            .is_none_or(|(best_zoom, best_area, _)| {
                zoom > *best_zoom + f32::EPSILON
                    || ((zoom - *best_zoom).abs() <= f32::EPSILON && area > *best_area)
            })
        {
            best = Some((zoom, area, viewport));
        }
    }
    best.map_or(from, |(_, _, viewport)| viewport)
}

fn valid_view_size(view: Size) -> bool {
    view.width.is_finite()
        && view.height.is_finite()
        && view.width > 0.0
        && view.height > 0.0
}

fn valid_rect(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.width.is_finite()
        && rect.size.height.is_finite()
        && rect.size.width > 0.0
        && rect.size.height > 0.0
}

fn inset_rect(view: Rect, insets: ViewportInsets, padding: f32) -> Rect {
    let (left, top, right, bottom) = insets.clamped(view.size);
    let visible_left = left;
    let visible_right = (view.size.width - right).max(left);
    let visible_top = top;
    let visible_bottom = (view.size.height - bottom).max(top);
    let inset_left = (visible_left + padding).min(visible_right);
    let inset_right = (visible_right - padding).max(inset_left);
    let inset_top = (visible_top + padding).min(visible_bottom);
    let inset_bottom = (visible_bottom - padding).max(inset_top);
    Rect::from_corners(
        Point::new(inset_left, inset_top),
        Point::new(inset_right, inset_bottom),
    )
}

fn free_rectangles(safe: Rect, occluders: &[Rect]) -> Vec<Rect> {
    let mut xs = vec![safe.origin.x, safe.right()];
    let mut ys = vec![safe.origin.y, safe.bottom()];
    for occluder in occluders {
        let left = occluder.origin.x.clamp(safe.origin.x, safe.right());
        let right = occluder.right().clamp(safe.origin.x, safe.right());
        let top = occluder.origin.y.clamp(safe.origin.y, safe.bottom());
        let bottom = occluder.bottom().clamp(safe.origin.y, safe.bottom());
        if left > safe.origin.x && left < safe.right() {
            xs.push(left);
        }
        if right > safe.origin.x && right < safe.right() {
            xs.push(right);
        }
        if top > safe.origin.y && top < safe.bottom() {
            ys.push(top);
        }
        if bottom > safe.origin.y && bottom < safe.bottom() {
            ys.push(bottom);
        }
    }
    sort_unique(&mut xs);
    sort_unique(&mut ys);
    let mut free = Vec::new();
    for (x_index, x) in xs.iter().enumerate() {
        for right in xs.iter().skip(x_index + 1) {
            let width = *right - *x;
            if width <= 0.0 {
                continue;
            }
            for (y_index, y) in ys.iter().enumerate() {
                for bottom in ys.iter().skip(y_index + 1) {
                    let height = *bottom - *y;
                    if height <= 0.0 {
                        continue;
                    }
                    let rect = Rect::new(Point::new(*x, *y), Size::new(width, height));
                    if occluders
                        .iter()
                        .any(|occluder| rects_overlap(rect, *occluder))
                    {
                        continue;
                    }
                    free.push(rect);
                }
            }
        }
    }
    free
}

fn sort_unique(values: &mut Vec<f32>) {
    values.sort_by(|left, right| left.total_cmp(right));
    values.dedup_by(|left, right| (*left - *right).abs() <= f32::EPSILON);
}

fn rects_overlap(left: Rect, right: Rect) -> bool {
    left.origin.x < right.right()
        && right.origin.x < left.right()
        && left.origin.y < right.bottom()
        && right.origin.y < left.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32, epsilon: f32) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn screen_world_round_trip() {
        let offsets = [
            Point::new(0.0, 0.0),
            Point::new(123.4, -56.7),
            Point::new(-500.0, 300.0),
        ];
        for zoom in [0.2, 1.0, 8.0] {
            for offset in offsets {
                let viewport = Viewport { offset, zoom };
                for index in 0..100 {
                    let world =
                        Point::new(index as f32 * 37.1 - 1800.0, index as f32 * -23.7 + 900.0);
                    let screen = world_to_screen(viewport, world);
                    let back = screen_to_world(viewport, screen);
                    assert_close(back.x, world.x, 1e-3 * world.x.abs().max(1.0));
                    assert_close(back.y, world.y, 1e-3 * world.y.abs().max(1.0));
                    let screen_back = world_to_screen(viewport, back);
                    assert_close(screen_back.x, screen.x, 1e-3 * screen.x.abs().max(1.0));
                    assert_close(screen_back.y, screen.y, 1e-3 * screen.y.abs().max(1.0));
                }
            }
        }
    }

    #[test]
    fn zoom_at_keeps_anchor_world_point() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let anchor = Point::new(400.0, 300.0);
        let world = screen_to_world(
            Viewport {
                offset: Point::new(100.0, 50.0),
                zoom: 1.0,
            },
            anchor,
        );
        let mut viewport = Viewport {
            offset: Point::new(100.0, 50.0),
            zoom: 1.0,
        };
        for index in 0..1000 {
            let factor = if index % 2 == 0 { 2.0 } else { 0.5 };
            viewport = zoom_at(viewport, anchor, factor, range);
            let current = screen_to_world(viewport, anchor);
            assert!((current.x - world.x).abs() <= 1e-2);
            assert!((current.y - world.y).abs() <= 1e-2);
        }
    }

    #[test]
    fn zoom_is_clamped_to_range() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let anchor = Point::new(320.0, 240.0);
        let viewport = Viewport {
            offset: Point::new(-40.0, 30.0),
            zoom: 1.0,
        };
        let world = screen_to_world(viewport, anchor);
        let zoomed_in = zoom_at(viewport, anchor, 1000.0, range);
        assert_close(zoomed_in.zoom, 8.0, 1e-6);
        let after_in = screen_to_world(zoomed_in, anchor);
        assert!((after_in.x - world.x).abs() <= 1e-3);
        assert!((after_in.y - world.y).abs() <= 1e-3);
        let zoomed_out = zoom_at(zoomed_in, anchor, 0.0001, range);
        assert_close(zoomed_out.zoom, 0.2, 1e-6);
        let after_out = screen_to_world(zoomed_out, anchor);
        assert!((after_out.x - world.x).abs() <= 1e-3);
        assert!((after_out.y - world.y).abs() <= 1e-3);
    }

    #[test]
    fn invalid_config_falls_back() {
        let config = GraphConfig {
            min_zoom: 0.0,
            max_zoom: f32::NAN,
            snap: Some(-1.0),
            connection_radius: f32::NAN,
            ..GraphConfig::default()
        };
        let (sanitized, issues) = sanitize_config(&config);
        assert_eq!(
            issues,
            vec![
                ConfigIssue::ZoomRange,
                ConfigIssue::Snap,
                ConfigIssue::ConnectionRadius,
            ]
        );
        assert_eq!(sanitized.min_zoom, 0.2);
        assert_eq!(sanitized.max_zoom, 8.0);
        assert_eq!(sanitized.snap, None);
        assert_eq!(sanitized.connection_radius, 0.0);
        let range = ZoomRange::from_config(&sanitized);
        let (viewport, issue) = sanitize_viewport(
            Viewport {
                offset: Point::new(f32::NAN, 5.0),
                zoom: 0.0,
            },
            range,
        );
        assert_eq!(issue, Some(ConfigIssue::Viewport));
        assert_eq!(viewport.zoom, 1.0);
        assert_eq!(viewport.offset, Point::new(0.0, 5.0));
    }

    #[test]
    fn snap_matches_master_rounding() {
        assert_eq!(snap_point(Point::new(7.9, 7.9), Some(16.0)).x, 0.0);
        assert_eq!(snap_point(Point::new(8.0, 8.0), Some(16.0)).x, 16.0);
        assert_eq!(snap_point(Point::new(-8.0, -8.0), Some(16.0)).x, 0.0);
        assert_eq!(snap_point(Point::new(-8.1, -8.1), Some(16.0)).x, -16.0);
        assert_eq!(snap_point(Point::new(7.9, 8.0), None), Point::new(7.9, 8.0));
    }

    #[test]
    fn grid_toggle_and_alt_preserve_group_offsets() {
        assert_eq!(snap_for_drag(Some(8.0), false), Some(8.0));
        assert_eq!(snap_for_drag(Some(8.0), true), None);
        assert_eq!(snap_for_drag(None, false), None);
        assert_eq!(snap_for_drag(None, true), Some(DRAG_SNAP_GRID));

        let primary_start = Point::new(5.0, 3.0);
        let raw = Point::new(13.0, -5.0);
        let snapped = snap_point(raw, snap_for_drag(Some(8.0), false));
        assert_eq!(snapped, Point::new(16.0, -8.0));
        let second_start = Point::new(7.0, 4.0);
        let delta = Point::new(snapped.x - primary_start.x, snapped.y - primary_start.y);
        assert_eq!(
            Point::new(second_start.x + delta.x, second_start.y + delta.y),
            Point::new(18.0, -7.0)
        );
        assert_eq!(snap_point(raw, snap_for_drag(None, false)), raw);
        assert_eq!(snap_point(raw, snap_for_drag(Some(8.0), true)), raw);
        assert_eq!(
            snap_point(raw, snap_for_drag(None, true)),
            Point::new(16.0, -8.0)
        );
    }

    #[test]
    fn alignment_overrides_grid_on_one_axis_with_stable_ties() {
        let moving = Rect::new(Point::new(13.0, 100.0), Size::new(100.0, 50.0));
        let exact = AlignmentCandidate {
            rect: Rect::new(Point::new(117.0, 400.0), Size::new(80.0, 20.0)),
            sequence: 0,
        };
        let inclusive = alignment_for(moving, &[exact]);
        assert_eq!(inclusive.x, Some((4.0, 117.0)));
        assert_eq!(inclusive.y, None);

        let beyond = AlignmentCandidate {
            rect: Rect::new(Point::new(117.01, 400.0), Size::new(80.0, 20.0)),
            sequence: 0,
        };
        assert_eq!(alignment_for(moving, &[beyond]).x, None);

        let mismatched = AlignmentCandidate {
            rect: Rect::new(Point::new(113.0, 400.0), Size::new(80.0, 20.0)),
            sequence: 0,
        };
        let matched = AlignmentCandidate {
            rect: Rect::new(Point::new(13.0, 400.0), Size::new(80.0, 20.0)),
            sequence: 9,
        };
        assert_eq!(
            alignment_for(moving, &[mismatched, matched]).x,
            Some((0.0, 13.0))
        );

        let selected = AlignmentCandidate {
            rect: Rect::new(Point::new(0.0, 154.0), Size::new(10.0, 0.0)),
            sequence: 2,
        };
        let draw_order = AlignmentCandidate {
            rect: Rect::new(Point::new(0.0, 146.0), Size::new(10.0, 0.0)),
            sequence: 1,
        };
        assert_eq!(
            alignment_for(moving, &[selected, draw_order]).y,
            Some((-4.0, 146.0))
        );

        assert_eq!(alignment_for(moving, &[]), Alignment::default());
    }

    #[test]
    fn fit_matches_master_padding_formula() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let bounds = Rect::new(Point::default(), Size::new(1000.0, 500.0));
        let viewport = fit_viewport(bounds, Size::new(800.0, 600.0), 0.1, range, ViewportInsets::default());
        assert_close(viewport.zoom, 0.728, 1e-4);
        assert_close(viewport.offset.x, 36.0, 1e-3);
        assert_close(viewport.offset.y, 118.0, 1e-3);
        let zero_bounds = fit_viewport(Rect::default(), Size::new(800.0, 600.0), 0.0, range, ViewportInsets::default());
        assert_eq!(zero_bounds.zoom, 8.0);
    }

    #[test]
    fn wheel_and_pinch_factors_match_master() {
        assert_close(wheel_zoom_factor(Some(100.0), None), 2f32.powf(0.2), 1e-6);
        assert_close(wheel_zoom_factor(None, Some(1.0)), 2f32.powf(0.05), 1e-6);
        assert_eq!(wheel_zoom_factor(None, None), 1.0);
        assert_close(pinch_zoom_factor(0.1).unwrap(), 1.1, 1e-6);
        assert_eq!(pinch_zoom_factor(-1.0), None);
    }

    #[test]
    fn center_viewport_clamps_zoom() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let view = Size::new(800.0, 600.0);
        let center = Point::new(500.0, 250.0);
        let viewport = center_viewport(center, 20.0, view, range, ViewportInsets::default());
        assert_eq!(viewport.zoom, 8.0);
        let screen = world_to_screen(viewport, center);
        assert_close(screen.x, 400.0, 1e-4);
        assert_close(screen.y, 300.0, 1e-4);
    }

    #[test]
    fn zoom_range_with_max_zoom_clamps_to_bounds() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let capped = range.with_max_zoom(1.4);
        assert_eq!(capped, ZoomRange { min: 0.2, max: 1.4 });
        assert_eq!(range.with_max_zoom(20.0), range);
        assert_eq!(range.with_max_zoom(0.1), ZoomRange { min: 0.2, max: 0.2 });
        for invalid in [f32::NAN, 0.0, -1.0, f32::INFINITY] {
            assert_eq!(range.with_max_zoom(invalid), range);
        }
        assert_eq!(capped.clamp(10.0), 1.4);
    }

    #[test]
    fn viewport_insets_center_and_fit_inside_the_uncovered_region() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let view = Size::new(800.0, 600.0);
        let insets = ViewportInsets::new(200.0, 100.0);
        let center = Point::new(0.0, 0.0);
        let viewport = center_viewport(center, 1.0, view, range, insets);
        let screen = world_to_screen(viewport, center);
        assert_close(screen.x, 450.0, 1e-4);
        assert_close(screen.y, 300.0, 1e-4);
        let bounds = Rect::new(Point::default(), Size::new(100.0, 100.0));
        let fit = fit_viewport(bounds, view, 0.0, range, insets);
        let screen = world_to_screen(fit, bounds.center());
        assert_close(screen.x, 450.0, 1e-3);
        assert_close(screen.y, 300.0, 1e-3);
        let clamped = ViewportInsets::new(600.0, 400.0);
        assert_eq!(clamped.visible_width(800.0), 0.0);
        assert_eq!(clamped.visible_center(view), Point::new(600.0, 300.0));
        let invalid = ViewportInsets::new(f32::NAN, f32::INFINITY);
        assert_eq!(invalid.visible_width(800.0), 800.0);
        assert_eq!(invalid.visible_center(view), Point::new(400.0, 300.0));
        let viewport = Viewport {
            offset: Point::new(0.0, 0.0),
            zoom: 1.0,
        };
        assert_eq!(
            insets.visible_world(viewport, view),
            Rect::new(Point::new(200.0, 0.0), Size::new(500.0, 600.0))
        );
        assert_eq!(
            clamped.visible_world(viewport, view),
            Rect::new(Point::new(600.0, 0.0), Size::new(0.0, 600.0))
        );
    }

    #[test]
    fn fit_viewport_respects_capped_max_zoom() {
        let range = ZoomRange::from_config(&GraphConfig::default()).with_max_zoom(1.4);
        let bounds = Rect::new(Point::default(), Size::new(100.0, 50.0));
        let viewport = fit_viewport(bounds, Size::new(800.0, 600.0), 0.4, range, ViewportInsets::default());
        assert_eq!(viewport.zoom, 1.4);
        let screen = world_to_screen(viewport, bounds.center());
        assert_close(screen.x, 400.0, 1e-3);
        assert_close(screen.y, 300.0, 1e-3);
    }

    #[test]
    fn fit_viewport_keeps_framed_content_below_the_top_toolbar_inset() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let bounds = Rect::new(Point::default(), Size::new(1000.0, 500.0));
        let view = Size::new(800.0, 600.0);
        let insets = ViewportInsets::full(0.0, 60.0, 0.0, 0.0);
        let viewport = fit_viewport(bounds, view, 0.1, range, insets);
        assert_close(viewport.zoom, 0.728, 1e-4);
        assert_close(viewport.offset.x, 36.0, 1e-3);
        assert_close(viewport.offset.y, 148.0, 1e-3);
        let screen = world_to_screen(viewport, bounds.origin);
        assert!(screen.y >= 60.0);
    }

    #[test]
    fn fit_with_occluders_keeps_empty_and_tiny_panes_finite() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let bounds = Rect::new(Point::default(), Size::new(1820.0, 3000.0));
        let occluders = [Rect::new(Point::new(0.0, 0.0), Size::new(120.0, 120.0))];
        for view in [
            Size::new(0.0, 0.0),
            Size::new(0.0, 600.0),
            Size::new(10.0, 10.0),
            Size::new(f32::NAN, 600.0),
        ] {
            let viewport = fit_viewport_with_occluders_and_hide_when_fitted(
                bounds,
                view,
                0.1,
                range,
                ViewportInsets::default(),
                &occluders,
                &[],
            );
            assert!(viewport.zoom.is_finite());
            assert!(viewport.zoom >= range.min);
            assert!(viewport.offset.x.is_finite());
            assert!(viewport.offset.y.is_finite());
        }
    }

    #[test]
    fn reveal_viewport_pans_minimally_clear_of_occluders_and_keeps_zoom() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let view = Size::new(712.0, 486.0);
        let from = Viewport {
            offset: Point::new(0.0, 0.0),
            zoom: 1.0,
        };
        let target = Rect::new(Point::new(440.0, 96.0), Size::new(280.0, 288.0));
        let margin = 16.0;
        let occluders = [
            Rect::new(Point::new(16.0, 16.0), Size::new(220.0, 44.0)),
            Rect::new(Point::new(16.0, 426.0), Size::new(180.0, 44.0)),
            Rect::new(Point::new(528.0, 366.0), Size::new(168.0, 104.0)),
        ];
        let viewport = reveal_viewport(
            target,
            from,
            view,
            range,
            ViewportInsets::default(),
            margin,
            &occluders,
        );
        assert_close(viewport.zoom, 1.0, 1e-6);
        assert!(viewport.offset.x < 0.0 || viewport.offset.y < 0.0);
        let screen_target = Rect::new(
            world_to_screen(viewport, target.origin),
            Size::new(target.size.width, target.size.height),
        );
        let padding = margin + REVEAL_CLEARANCE_PX;
        assert!(screen_target.origin.x >= padding - 1e-3);
        assert!(screen_target.origin.y >= padding - 1e-3);
        assert!(screen_target.right() <= view.width - padding + 1e-3);
        assert!(screen_target.bottom() <= view.height - padding + 1e-3);
        let overlaps = |left: Rect, right: Rect| {
            left.origin.x < right.right()
                && right.origin.x < left.right()
                && left.origin.y < right.bottom()
                && right.origin.y < left.bottom()
        };
        for occluder in &occluders {
            assert!(!overlaps(screen_target, occluder.inflate(padding)));
        }
        let clear = Rect::new(Point::new(100.0, 100.0), Size::new(100.0, 80.0));
        assert_eq!(
            reveal_viewport(
                clear,
                from,
                view,
                range,
                ViewportInsets::default(),
                margin,
                &occluders,
            ),
            from
        );
    }

    #[test]
    fn reveal_viewport_zooms_out_when_target_cannot_fit_at_current_zoom() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let view = Size::new(400.0, 300.0);
        let from = Viewport {
            offset: Point::new(0.0, 0.0),
            zoom: 2.0,
        };
        let target = Rect::new(Point::new(10.0, 10.0), Size::new(300.0, 200.0));
        let margin = 8.0;
        let occluders = [Rect::new(Point::new(0.0, 0.0), Size::new(120.0, 40.0))];
        let viewport = reveal_viewport(
            target,
            from,
            view,
            range,
            ViewportInsets::default(),
            margin,
            &occluders,
        );
        assert!(viewport.zoom < from.zoom);
        assert!(viewport.zoom >= range.min);
        let screen_target = Rect::new(
            world_to_screen(viewport, target.origin),
            Size::new(target.size.width * viewport.zoom, target.size.height * viewport.zoom),
        );
        let padding = margin + REVEAL_CLEARANCE_PX;
        assert!(screen_target.origin.x >= padding - 1e-2);
        assert!(screen_target.origin.y >= padding - 1e-2);
        assert!(screen_target.right() <= view.width - padding + 1e-2);
        assert!(screen_target.bottom() <= view.height - padding + 1e-2);
        let inflated = occluders[0].inflate(padding);
        let overlaps = screen_target.origin.x < inflated.right()
            && inflated.origin.x < screen_target.right()
            && screen_target.origin.y < inflated.bottom()
            && inflated.origin.y < screen_target.bottom();
        assert!(!overlaps);
    }

    #[test]
    fn reveal_viewport_keeps_zoom_when_only_the_required_bounds_fit() {
        let range = ZoomRange::from_config(&GraphConfig::default());
        let view = Size::new(400.0, 300.0);
        let from = Viewport {
            offset: Point::new(0.0, 0.0),
            zoom: 1.0,
        };
        let required = Rect::new(Point::new(50.0, 50.0), Size::new(100.0, 80.0));
        let oversized = Rect::new(Point::new(50.0, 50.0), Size::new(380.0, 280.0));
        let fitted = reveal_viewport_with_required(
            oversized,
            required,
            from,
            view,
            range,
            ViewportInsets::default(),
            8.0,
            &[],
        );
        assert_eq!(fitted, from);
        let required_clipped = Rect::new(Point::new(350.0, 50.0), Size::new(100.0, 80.0));
        let panned = reveal_viewport_with_required(
            oversized,
            required_clipped,
            from,
            view,
            range,
            ViewportInsets::default(),
            8.0,
            &[],
        );
        assert_close(panned.zoom, 1.0, 1e-6);
        assert_close(panned.offset.x, -64.0, 1e-3);
        assert_close(panned.offset.y, 0.0, 1e-3);
        let preferred_clipped = Rect::new(Point::new(350.0, 50.0), Size::new(100.0, 80.0));
        let preferred_panned = reveal_viewport_with_required(
            preferred_clipped,
            required,
            from,
            view,
            range,
            ViewportInsets::default(),
            8.0,
            &[],
        );
        assert_close(preferred_panned.zoom, 1.0, 1e-6);
        assert_close(preferred_panned.offset.x, -64.0, 1e-3);
        assert_close(preferred_panned.offset.y, 0.0, 1e-3);
    }
}
