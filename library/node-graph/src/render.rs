use std::collections::BTreeMap;

use gpui_kit::BorderStyle;
use gpui_kit::Bounds;
use gpui_kit::Corners;
use gpui_kit::FillOptions;
use gpui_kit::FillRule;
use gpui_kit::Hsla;
use gpui_kit::PathBuilder;
use gpui_kit::PathStyle;
use gpui_kit::Pixels;
use gpui_kit::Size as PixelSize;
use gpui_kit::Window;
use gpui_kit::fill;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::quad;
use gpui_kit::transparent_black;
use theme::AppTheme;
use theme::Elevation;

use crate::contracts::EdgeStyle;
use crate::contracts::GridStyle;
use crate::contracts::Point;
use crate::contracts::PortSide;
use crate::contracts::Rect;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::edge_path::EdgeGeometry;
use crate::interaction::ConnectionPreview;
use crate::spatial::PortHit;
use crate::viewport::screen_to_world;
use crate::viewport::world_to_screen;

type PixelPoint = gpui_kit::Point<Pixels>;
pub(crate) type FrameBatches = BTreeMap<Hsla, Vec<Bounds<Pixels>>>;

pub(crate) const OVERSCAN_PX: f32 = 200.0;
const PORT_DIAMETER_PX: f32 = 9.0;
const PORT_BORDER_PX: f32 = 1.5;
pub(crate) const MIN_GRID_SPACING_PX: f32 = 12.0;
pub(crate) const DIMMED_EDGE_OPACITY: f32 = 0.35;
pub(crate) const EDGE_FLOW_DASH_PX: f32 = 8.0;
pub(crate) const EDGE_FLOW_GAP_PX: f32 = 6.0;
pub(crate) const EDGE_FLOW_PERIOD_PX: f32 = EDGE_FLOW_DASH_PX + EDGE_FLOW_GAP_PX;
pub(crate) const EDGE_FLOW_SPEED_PX_PER_SEC: f32 = 28.0;

pub(crate) fn grid_spacing(grid_size: f32, zoom: f32) -> f32 {
    if !grid_size.is_finite() || grid_size <= 0.0 {
        return grid_size;
    }
    let mut spacing = grid_size;
    while spacing * zoom < MIN_GRID_SPACING_PX {
        let doubled = spacing * 2.0;
        if !doubled.is_finite() {
            break;
        }
        spacing = doubled;
    }
    spacing
}

pub(crate) fn grid_dots(view: Size, viewport: Viewport, spacing_world: f32) -> Vec<Point> {
    if !spacing_world.is_finite() || spacing_world <= 0.0 {
        return Vec::new();
    }
    let top_left = screen_to_world(viewport, Point::new(0.0, 0.0));
    let bottom_right = screen_to_world(viewport, Point::new(view.width, view.height));
    let start_x = (top_left.x / spacing_world).floor() * spacing_world;
    let start_y = (top_left.y / spacing_world).floor() * spacing_world;
    let mut dots = Vec::new();
    let mut y = start_y;
    while y <= bottom_right.y {
        let mut x = start_x;
        while x <= bottom_right.x {
            dots.push(Point::new(x, y));
            x += spacing_world;
        }
        y += spacing_world;
    }
    dots
}

pub(crate) fn paint_background(
    bounds: Bounds<Pixels>,
    viewport: Viewport,
    grid: GridStyle,
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    window.paint_quad(fill(bounds, theme.colors.surface.canvas));
    if grid == GridStyle::Hidden {
        return true;
    }
    let grid_size = f32::from(theme.style.canvas.grid_size);
    if !grid_size.is_finite() || grid_size <= 0.0 {
        return true;
    }
    let spacing = grid_spacing(grid_size, viewport.zoom);
    let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
    let diameter = f32::from(theme.style.canvas.grid_dot);
    let radius = diameter / 2.0;
    let centers: Vec<PixelPoint> = grid_dots(view, viewport, spacing)
        .into_iter()
        .map(|dot| {
            let screen = world_to_screen(viewport, dot);
            point(
                bounds.origin.x + px(screen.x),
                bounds.origin.y + px(screen.y),
            )
        })
        .collect();
    if centers.is_empty() {
        return true;
    }
    let mut builder = PathBuilder::fill();
    let outline = dot_outline(radius);
    for center in &centers {
        add_dot(&mut builder, *center, &outline);
    }
    match builder.build() {
        Ok(path) => {
            window.paint_path(path, theme.colors.canvas.grid);
            true
        }
        Err(_) => {
            for center in centers {
                let dot_bounds = Bounds::new(
                    point(center.x - px(radius), center.y - px(radius)),
                    PixelSize::new(px(diameter), px(diameter)),
                );
                window.paint_quad(
                    fill(dot_bounds, theme.colors.canvas.grid).corner_radii(px(radius)),
                );
            }
            false
        }
    }
}

fn dot_outline(radius: f32) -> [(f32, f32); 8] {
    std::array::from_fn(|index| {
        let angle = std::f32::consts::FRAC_PI_8 + index as f32 * std::f32::consts::FRAC_PI_4;
        (radius * angle.cos(), radius * angle.sin())
    })
}

fn add_dot(builder: &mut PathBuilder, center: PixelPoint, outline: &[(f32, f32); 8]) {
    let [(first_x, first_y), rest @ ..] = *outline;
    builder.move_to(point(center.x + px(first_x), center.y + px(first_y)));
    for (x, y) in rest {
        builder.line_to(point(center.x + px(x), center.y + px(y)));
    }
    builder.close();
}

pub(crate) fn paint_edge(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) -> bool {
    paint_edge_batch(
        std::iter::once(geometry),
        viewport,
        origin,
        width,
        color,
        window,
    )
}

pub(crate) fn paint_edge_batch<'a>(
    geometries: impl IntoIterator<Item = &'a EdgeGeometry>,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) -> bool {
    let mut geometries = geometries.into_iter().peekable();
    if geometries.peek().is_none() {
        return true;
    }
    let mut builder = PathBuilder::stroke(width);
    if !geometries.all(|geometry| append_edge(&mut builder, geometry, viewport, origin)) {
        return false;
    }
    match builder.build() {
        Ok(path) => {
            window.paint_path(path, color);
            true
        }
        Err(_) => false,
    }
}

fn append_edge(
    builder: &mut PathBuilder,
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
) -> bool {
    let Some(first) = geometry.samples.first() else {
        return false;
    };
    builder.move_to(screen_point(*first, viewport, origin));
    match geometry.style {
        EdgeStyle::Bezier => {
            let [_, control_a, control_b, end] = geometry.points.as_slice() else {
                return false;
            };
            builder.cubic_bezier_to(
                screen_point(*end, viewport, origin),
                screen_point(*control_a, viewport, origin),
                screen_point(*control_b, viewport, origin),
            );
        }
        EdgeStyle::Polyline => {
            for sample in geometry.points.iter().skip(1) {
                builder.line_to(screen_point(*sample, viewport, origin));
            }
        }
    }
    true
}

pub(crate) fn dash_segments(
    samples: &[Point],
    viewport: Viewport,
    dash_px: f32,
    gap_px: f32,
    phase_px: f32,
) -> Vec<Vec<Point>> {
    let period = dash_px + gap_px;
    if !dash_px.is_finite()
        || !gap_px.is_finite()
        || !phase_px.is_finite()
        || dash_px <= 0.0
        || gap_px < 0.0
        || period <= 0.0
    {
        return Vec::new();
    }
    if samples.len() < 2 {
        return Vec::new();
    }
    let points: Vec<Point> = samples
        .iter()
        .map(|sample| world_to_screen(viewport, *sample))
        .collect();
    if points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Vec::new();
    }
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        let start = pair[0];
        let end = pair[1];
        let length = ((end.x - start.x).powi(2) + (end.y - start.y).powi(2)).sqrt();
        if !length.is_finite() {
            return Vec::new();
        }
        if length <= 0.0 {
            continue;
        }
        let segment_end = travelled + length;
        let mut cursor = travelled;
        while cursor < segment_end {
            let phase = (cursor - phase_px).rem_euclid(period);
            let solid = phase < dash_px;
            let step = if solid {
                (dash_px - phase).max(0.0)
            } else {
                period - phase
            };
            let next = (cursor + step).min(segment_end);
            if next <= cursor {
                break;
            }
            if solid {
                if current.is_empty() {
                    current.push(interpolate(start, end, (cursor - travelled) / length));
                }
                current.push(interpolate(start, end, (next - travelled) / length));
            } else if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            cursor = next;
        }
        travelled = segment_end;
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

pub(crate) fn paint_edge_dashed(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    phase_px: f32,
    window: &mut Window,
) -> bool {
    let phase_px = phase_px.rem_euclid(EDGE_FLOW_PERIOD_PX);
    let segments = dash_segments(
        &geometry.samples,
        viewport,
        EDGE_FLOW_DASH_PX,
        EDGE_FLOW_GAP_PX,
        phase_px,
    );
    if segments.is_empty() {
        return paint_edge(geometry, viewport, origin, width, color, window);
    }
    let mut builder = PathBuilder::stroke(width);
    for segment in &segments {
        let Some(first) = segment.first() else {
            continue;
        };
        builder.move_to(point(origin.x + px(first.x), origin.y + px(first.y)));
        for sample in segment.iter().skip(1) {
            builder.line_to(point(origin.x + px(sample.x), origin.y + px(sample.y)));
        }
    }
    match builder.build() {
        Ok(path) => {
            window.paint_path(path, color);
            true
        }
        Err(_) => false,
    }
}

fn interpolate(start: Point, end: Point, t: f32) -> Point {
    Point::new(
        start.x + (end.x - start.x) * t,
        start.y + (end.y - start.y) * t,
    )
}

pub(crate) fn paint_node_frame(
    bounds: Bounds<Pixels>,
    zoom: f32,
    selected: bool,
    theme: &AppTheme,
    window: &mut Window,
) {
    let radius = px(f32::from(theme.style.radius.md) * zoom);
    let corners = Corners::all(radius);
    let shadows = theme.shadow(Elevation::Node);
    window.paint_drop_shadows(bounds, corners, &shadows);
    window.paint_quad(fill(bounds, theme.colors.surface.node).corner_radii(corners));
    window.paint_inset_shadows(bounds, corners, &shadows);
    let (border_width, border_color) = if selected {
        (theme.style.focus_ring_width(), theme.colors.border.focus)
    } else {
        (theme.style.border.width, theme.colors.border.default)
    };
    window.paint_quad(
        fill(bounds, transparent_black())
            .corner_radii(corners)
            .border_widths(border_width)
            .border_color(border_color),
    );
}

pub(crate) fn paint_ports(ports: &[PixelPoint], theme: &AppTheme, window: &mut Window) {
    let radius = px(PORT_DIAMETER_PX / 2.0);
    for port in ports {
        let bounds = Bounds::new(
            point(port.x - radius, port.y - radius),
            PixelSize::new(px(PORT_DIAMETER_PX), px(PORT_DIAMETER_PX)),
        );
        window.paint_quad(
            fill(bounds, theme.colors.surface.node)
                .corner_radii(radius)
                .border_widths(px(PORT_BORDER_PX))
                .border_color(theme.colors.canvas.port),
        );
    }
}

pub(crate) fn group_frames_by_color(
    frames: impl IntoIterator<Item = (Hsla, Bounds<Pixels>)>,
) -> FrameBatches {
    let mut batches = FrameBatches::new();
    for (color, frame) in frames {
        batches.entry(color).or_default().push(frame);
    }
    batches
}

pub(crate) fn paint_node_batches(
    frames: &FrameBatches,
    ports: &[PixelPoint],
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    let mut all_paths_built = true;
    for (&color, bounds) in frames {
        let mut builder = batch_fill();
        for frame in bounds {
            builder.move_to(frame.origin);
            builder.line_to(frame.top_right());
            builder.line_to(frame.bottom_right());
            builder.line_to(frame.bottom_left());
            builder.close();
        }
        match builder.build() {
            Ok(path) => window.paint_path(path, color),
            Err(_) => {
                all_paths_built = false;
                for frame in bounds {
                    window.paint_quad(fill(*frame, color));
                }
            }
        }
    }
    if !ports.is_empty() {
        let mut border_builder = batch_fill();
        let mut fill_builder = batch_fill();
        let radius = PORT_DIAMETER_PX / 2.0;
        let outline = dot_outline(radius);
        let inset = dot_outline(radius - PORT_BORDER_PX);
        for port in ports {
            add_dot(&mut border_builder, *port, &outline);
            add_dot(&mut fill_builder, *port, &inset);
        }
        if let (Ok(border), Ok(fill)) = (border_builder.build(), fill_builder.build()) {
            window.paint_path(border, theme.colors.canvas.port);
            window.paint_path(fill, theme.colors.surface.node);
        } else {
            all_paths_built = false;
            paint_ports(ports, theme, window);
        }
    }
    all_paths_built
}

fn batch_fill() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }))
}

pub(crate) fn paint_connection_preview(
    from: &PortHit,
    preview: &ConnectionPreview,
    target: Option<&PortHit>,
    viewport: Viewport,
    origin: PixelPoint,
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    let (end, end_side) = match target {
        Some(hit) => (hit.position, hit.side),
        None => (preview.end, opposite_side(from.side)),
    };
    let geometry =
        EdgeGeometry::compute(EdgeStyle::Bezier, from.position, from.side, end, end_side);
    paint_edge(
        &geometry,
        viewport,
        origin,
        px(f32::from(theme.style.canvas.edge_active_width)),
        theme.colors.canvas.edge_active,
        window,
    )
}

pub(crate) fn paint_marquee(
    marquee: Rect,
    viewport: Viewport,
    origin: PixelPoint,
    theme: &AppTheme,
    window: &mut Window,
) {
    let top_left = world_to_screen(viewport, Point::new(marquee.origin.x, marquee.origin.y));
    let bottom_right = world_to_screen(viewport, Point::new(marquee.right(), marquee.bottom()));
    let bounds = Bounds::new(
        point(origin.x + px(top_left.x), origin.y + px(top_left.y)),
        PixelSize::new(
            px(bottom_right.x - top_left.x),
            px(bottom_right.y - top_left.y),
        ),
    );
    window.paint_quad(fill(bounds, theme.colors.state.selected));
    window.paint_quad(quad(
        bounds,
        0.0,
        transparent_black(),
        px(1.0),
        theme.colors.canvas.edge_active,
        BorderStyle::Solid,
    ));
}

fn opposite_side(side: PortSide) -> PortSide {
    match side {
        PortSide::Top => PortSide::Bottom,
        PortSide::Right => PortSide::Left,
        PortSide::Bottom => PortSide::Top,
        PortSide::Left => PortSide::Right,
    }
}

fn screen_point(world: Point, viewport: Viewport, origin: PixelPoint) -> PixelPoint {
    let screen = world_to_screen(viewport, world);
    point(origin.x + px(screen.x), origin.y + px(screen.y))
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

    fn segment_length(points: &[Point]) -> f32 {
        points
            .windows(2)
            .map(|pair| ((pair[1].x - pair[0].x).powi(2) + (pair[1].y - pair[0].y).powi(2)).sqrt())
            .sum()
    }

    #[test]
    fn grid_spacing_doubles_below_minimum() {
        assert_eq!(grid_spacing(16.0, 0.2), 64.0);
        assert_eq!(grid_spacing(16.0, 1.0), 16.0);
    }

    #[test]
    fn grid_dots_align_to_world_multiples() {
        let viewport = Viewport {
            offset: Point::new(10.0, 20.0),
            zoom: 2.0,
        };
        let dots = grid_dots(Size::new(200.0, 100.0), viewport, 16.0);
        assert!(!dots.is_empty());
        for dot in dots {
            assert_eq!(dot.x % 16.0, 0.0);
            assert_eq!(dot.y % 16.0, 0.0);
        }
    }

    #[test]
    fn dot_outline_is_a_closed_octagon_on_the_radius() {
        let outline = dot_outline(1.0);
        for (x, y) in outline {
            assert!(((x * x + y * y).sqrt() - 1.0).abs() < 1e-5);
        }
        let xs = outline.map(|(x, _)| x);
        let ys = outline.map(|(_, y)| y);
        assert!(xs.iter().any(|x| *x > 0.9) && xs.iter().any(|x| *x < -0.9));
        assert!(ys.iter().any(|y| *y > 0.9) && ys.iter().any(|y| *y < -0.9));
    }

    #[test]
    fn frame_batches_group_nonadjacent_frames_of_the_same_color() {
        let theme =
            theme::ThemeRegistry::with_builtins().resolve(&theme::ThemePreference::default(), None);
        let muted = theme.colors.text.muted;
        let success = theme.colors.status.success;
        let size = PixelSize::new(px(10.0), px(15.0));
        let first = Bounds::new(point(px(0.0), px(0.0)), size);
        let second = Bounds::new(point(px(15.0), px(0.0)), size);
        let third = Bounds::new(point(px(30.0), px(0.0)), size);

        let batches = group_frames_by_color([(muted, first), (success, second), (muted, third)]);

        assert_eq!(
            batches,
            FrameBatches::from([(muted, vec![first, third]), (success, vec![second])])
        );
    }

    #[test]
    fn edge_path_appends_bezier_and_polyline_contours() {
        let bezier = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::default(),
            PortSide::Right,
            Point::new(100.0, 50.0),
            PortSide::Left,
        );
        let mut polyline = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(20.0, 70.0),
            PortSide::Right,
            Point::new(110.0, 120.0),
            PortSide::Left,
        );
        let mut builder = PathBuilder::stroke(px(1.0));
        let viewport = Viewport::default();
        let origin = PixelPoint::default();
        assert!(append_edge(&mut builder, &bezier, viewport, origin));
        assert!(append_edge(&mut builder, &polyline, viewport, origin));
        assert!(builder.build().is_ok());
        polyline.samples.clear();
        let mut builder = PathBuilder::stroke(px(1.0));
        assert!(!append_edge(&mut builder, &polyline, viewport, origin));
    }

    #[test]
    fn dash_segments_split_polyline_and_advance_with_phase() {
        let viewport = Viewport::default();
        let samples = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let segments = dash_segments(&samples, viewport, 10.0, 10.0, 0.0);
        assert_eq!(segments.len(), 5);
        for segment in &segments {
            assert_eq!(segment.len(), 2);
            assert_close(segment_length(segment), 10.0, 1e-3);
        }
        assert_eq!(
            dash_segments(&samples, viewport, 10.0, 10.0, 20.0),
            segments
        );
        let advanced = dash_segments(&samples, viewport, 10.0, 10.0, 5.0);
        let first = advanced.first().and_then(|segment| segment.first());
        assert!(first.is_some_and(|point| (point.x - 5.0).abs() < 1e-3));
        let corner = [
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 50.0),
        ];
        let corner_segments = dash_segments(&corner, viewport, 60.0, 10.0, 0.0);
        assert_eq!(corner_segments.len(), 2);
        assert_eq!(corner_segments[0].len(), 3);
        assert_close(corner_segments[0][1].x, 50.0, 1e-3);
        assert_close(corner_segments[0][1].y, 0.0, 1e-3);
        assert_close(corner_segments[0][2].x, 50.0, 1e-3);
        assert_close(corner_segments[0][2].y, 10.0, 1e-3);
        let second_start = corner_segments[1].first().copied().unwrap_or_default();
        assert_close(second_start.x, 50.0, 1e-3);
        assert_close(second_start.y, 20.0, 1e-3);
    }

    #[test]
    fn dash_segments_handle_degenerate_and_invalid_inputs() {
        let viewport = Viewport::default();
        assert!(dash_segments(&[], viewport, 10.0, 10.0, 0.0).is_empty());
        assert!(dash_segments(&[Point::default()], viewport, 10.0, 10.0, 0.0).is_empty());
        assert!(
            dash_segments(
                &[Point::new(5.0, 5.0), Point::new(5.0, 5.0)],
                viewport,
                10.0,
                10.0,
                0.0
            )
            .is_empty()
        );
        let samples = [Point::new(0.0, 0.0), Point::new(10.0, 0.0)];
        for (dash, gap) in [(0.0, 10.0), (-1.0, 10.0), (10.0, -1.0), (5.0, -5.0)] {
            assert!(dash_segments(&samples, viewport, dash, gap, 0.0).is_empty());
        }
        assert!(dash_segments(&samples, viewport, f32::NAN, 10.0, 0.0).is_empty());
    }
}
