use crate::contracts::{GraphConfig, Point, Rect, Size, Viewport};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomRange {
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ViewportInsets {
    left: f32,
    right: f32,
}

impl ViewportInsets {
    pub(crate) fn new(left: f32, right: f32) -> Self {
        Self {
            left: sanitize_inset(left),
            right: sanitize_inset(right),
        }
    }

    fn clamped(self, view_width: f32) -> (f32, f32) {
        let width = if view_width.is_finite() {
            view_width.max(0.0)
        } else {
            0.0
        };
        let left = self.left.min(width).max(0.0);
        let right = self.right.min((width - left).max(0.0)).max(0.0);
        (left, right)
    }

    pub(crate) fn visible_width(self, view_width: f32) -> f32 {
        let width = if view_width.is_finite() {
            view_width.max(0.0)
        } else {
            0.0
        };
        let (left, right) = self.clamped(width);
        (width - left - right).max(0.0)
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
        let (left, right) = self.clamped(width);
        Point::new(left + (width - left - right).max(0.0) / 2.0, height / 2.0)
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
        let (left, right) = self.clamped(width);
        Rect::from_corners(
            screen_to_world(viewport, Point::new(left, 0.0)),
            screen_to_world(viewport, Point::new((width - right).max(left), height)),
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
    let padding = if padding.is_finite() && padding >= 0.0 {
        padding
    } else {
        0.0
    };
    let visible_width = insets.visible_width(view.width);
    let pad_x = ((visible_width - visible_width / (1.0 + padding)) * 0.5).floor();
    let pad_y = ((view.height - view.height / (1.0 + padding)) * 0.5).floor();
    let available_width = visible_width - pad_x * 2.0;
    let available_height = view.height - pad_y * 2.0;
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
    let zoom = range.clamp(zoom_x.min(zoom_y));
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
}
