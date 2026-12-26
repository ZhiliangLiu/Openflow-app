use std::collections::BTreeMap;

use gpui_kit::BorderStyle;
use gpui_kit::Bounds;
use gpui_kit::Corners;
use gpui_kit::FillOptions;
use gpui_kit::FillRule;
use gpui_kit::Hsla;
use gpui_kit::Path;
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
use theme::CanvasStyleTokens;
use theme::Category;
use theme::Elevation;
use tracing::trace;

use crate::contracts::EdgePresentation;
use crate::contracts::EdgeStyle;
use crate::contracts::GraphEdge;
use crate::contracts::GridStyle;
use crate::contracts::Point;
use crate::contracts::PortRef;
use crate::contracts::PortSide;
use crate::contracts::Rect;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::data::GraphData;
use crate::edge_path::EdgeGeometry;
use crate::edge_path::EdgeHitDetail;
use crate::edge_path::cubics;
use crate::viewport::AlignmentGuide;
use crate::viewport::GuideAxis;
use crate::viewport::screen_to_world;
use crate::viewport::world_to_screen;

type PixelPoint = gpui_kit::Point<Pixels>;
pub(crate) type FrameBatches = Vec<(Hsla, Vec<Bounds<Pixels>>)>;

pub(crate) const OVERSCAN_PX: f32 = 200.0;
pub(crate) const MIN_GRID_SPACING_PX: f32 = 12.0;
pub(crate) const DIMMED_EDGE_OPACITY: f32 = 0.50;
pub(crate) const MIN_EDGE_STRENGTH: f32 = 0.08;
const WEAK_EDGE_FADED_ZOOM: f32 = 0.20;
const LONG_EDGE_START: f32 = 900.0;
const LONG_EDGE_END: f32 = 2700.0;
const FULL_STRETCH_DIMMING: f32 = 0.25;
const FULL_WIDTH_CARD_EDGES: f32 = 8.0;
const ARROW_LENGTH_PX: f32 = 10.0;
pub(crate) const ARROW_SPREAD: f32 = 0.45;
pub(crate) const RUN_GLOW_WIDTH_PX: f32 = 8.0;
pub(crate) const RUN_DOT_DIAMETER_PX: f32 = 4.0;
pub(crate) const NODE_STRIP_HEIGHT_PX: f32 = 2.0;
pub(crate) const SELECTION_OUTLINE_PX: f32 = 2.0;
pub(crate) const MARQUEE_OUTLINE_PX: f32 = 1.0;
pub(crate) const GUIDE_WIDTH_PX: f32 = 1.0;
pub(crate) const SIMPLIFY_BEZIER_MAX_ZOOM: f32 = 0.25;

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
    if !spacing_world.is_finite()
        || spacing_world <= 0.0
        || !view.width.is_finite()
        || !view.height.is_finite()
        || view.width <= 0.0
        || view.height <= 0.0
    {
        return Vec::new();
    }
    let top_left = screen_to_world(viewport, Point::new(0.0, 0.0));
    let bottom_right = screen_to_world(viewport, Point::new(view.width, view.height));
    if !top_left.x.is_finite()
        || !top_left.y.is_finite()
        || !bottom_right.x.is_finite()
        || !bottom_right.y.is_finite()
    {
        return Vec::new();
    }
    let spacing = f64::from(spacing_world);
    let min_col_f = (f64::from(top_left.x) / spacing).floor();
    let max_col_f = (f64::from(bottom_right.x) / spacing).floor();
    let min_row_f = (f64::from(top_left.y) / spacing).floor();
    let max_row_f = (f64::from(bottom_right.y) / spacing).floor();
    if !min_col_f.is_finite()
        || !max_col_f.is_finite()
        || !min_row_f.is_finite()
        || !max_row_f.is_finite()
        || min_col_f < i64::MIN as f64
        || max_col_f > i64::MAX as f64
        || min_row_f < i64::MIN as f64
        || max_row_f > i64::MAX as f64
    {
        return Vec::new();
    }
    let first_col = min_col_f as i64;
    let last_col = max_col_f as i64;
    let first_row = min_row_f as i64;
    let last_row = max_row_f as i64;
    let cols = last_col.saturating_sub(first_col).saturating_add(1);
    let rows = last_row.saturating_sub(first_row).saturating_add(1);
    if cols <= 0 || rows <= 0 || cols.saturating_mul(rows) > 100_000 {
        return Vec::new();
    }
    let mut dots = Vec::with_capacity((cols * rows) as usize);
    for row in first_row..=last_row {
        let y = (row as f64 * spacing) as f32;
        if y > bottom_right.y {
            continue;
        }
        for col in first_col..=last_col {
            let x = (col as f64 * spacing) as f32;
            if x > bottom_right.x {
                continue;
            }
            dots.push(Point::new(x, y));
        }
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
    let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
    if view.width <= 0.0 || view.height <= 0.0 || viewport.zoom <= 0.0 {
        return true;
    }
    let spacing = grid_spacing(grid_size, viewport.zoom);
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
    let mut builder = batch_fill();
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeStroke {
    pub(crate) width: f32,
    pub(crate) strength: f32,
}

pub(crate) fn resting_edge_stroke(
    edge: &GraphEdge,
    geometry: &EdgeGeometry,
    tokens: &CanvasStyleTokens,
) -> EdgeStroke {
    let (width, strength) = if edge.quiet {
        (tokens.edge_quiet_width, tokens.edge_quiet_strength)
    } else {
        (tokens.edge_width, 1.0)
    };
    let length = (geometry.to.x - geometry.from.x).hypot(geometry.to.y - geometry.from.y);
    let stretch = ((length - LONG_EDGE_START) / (LONG_EDGE_END - LONG_EDGE_START)).clamp(0.0, 1.0);
    let base_dimming = edge.dimming.clamp(0.0, 1.0);
    let stretch_share = if edge.quiet {
        1.0
    } else {
        (base_dimming / FULL_STRETCH_DIMMING).min(1.0)
    };
    let dimming = base_dimming.max(stretch * stretch_share);
    EdgeStroke {
        width: f32::from(width),
        strength: strength * (1.0 - dimming * (1.0 - tokens.edge_dimmed_strength)),
    }
}

pub(crate) fn card_edge_width(resting: f32, active: f32, card_edges: usize) -> f32 {
    let share = (FULL_WIDTH_CARD_EDGES / card_edges.max(1) as f32).min(1.0);
    resting + (active - resting) * share
}

pub(crate) fn focus_dim(focus_active: bool) -> f32 {
    if focus_active {
        DIMMED_EDGE_OPACITY
    } else {
        1.0
    }
}

pub(crate) fn weak_edge_fade(zoom: f32) -> f32 {
    ((zoom - WEAK_EDGE_FADED_ZOOM) / (FAR_ZOOM_SHADOW_THRESHOLD - WEAK_EDGE_FADED_ZOOM))
        .clamp(0.0, 1.0)
}

pub(crate) fn visible_edge_strength(strength: f32, focus_dim: f32, weak_fade: f32) -> f32 {
    strength * (weak_fade + (1.0 - weak_fade) * strength) * focus_dim
}

pub(crate) fn arrow_length(zoom: f32) -> f32 {
    if zoom >= FAR_ZOOM_SHADOW_THRESHOLD {
        ARROW_LENGTH_PX
    } else {
        0.0
    }
}

pub(crate) fn build_arrowheads<'a>(
    geometries: impl IntoIterator<Item = &'a EdgeGeometry>,
    viewport: Viewport,
    origin: PixelPoint,
) -> Option<Path> {
    let length = arrow_length(viewport.zoom);
    let mut geometries = geometries.into_iter().peekable();
    if length <= 0.0 || geometries.peek().is_none() {
        return None;
    }
    let mut builder = batch_fill();
    for geometry in geometries {
        let tip = screen_point(geometry.to, viewport, origin);
        let [left, right] = arrow_base(geometry.to_side, length);
        builder.move_to(tip);
        builder.line_to(tip + left);
        builder.line_to(tip + right);
        builder.close();
    }
    builder.build().ok()
}

fn arrow_base(to_side: PortSide, length: f32) -> [PixelPoint; 2] {
    let spread = length * ARROW_SPREAD;
    let [left, right] = match to_side {
        PortSide::Left => [(-length, -spread), (-length, spread)],
        PortSide::Right => [(length, spread), (length, -spread)],
        PortSide::Top => [(spread, -length), (-spread, -length)],
        PortSide::Bottom => [(-spread, length), (spread, length)],
    };
    [point(px(left.0), px(left.1)), point(px(right.0), px(right.1))]
}

pub(crate) fn paint_edge(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) -> bool {
    paint_edge_batch(&[geometry], viewport, canvas, width, color, window)
}

pub(crate) fn paint_active_edges<'a>(
    edges: impl IntoIterator<Item = (&'a EdgeGeometry, f32)>,
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    color: Hsla,
    elbows: bool,
    window: &mut Window,
) -> bool {
    let mut by_width: BTreeMap<u32, Vec<&EdgeGeometry>> = BTreeMap::new();
    for (geometry, width) in edges {
        by_width.entry(width.to_bits()).or_default().push(geometry);
    }
    let mut painted = true;
    for (width, geometries) in by_width {
        let width = px(f32::from_bits(width));
        for group in geometries.chunks(ACTIVE_EDGE_GROUP) {
            if elbows {
                paint_edge_batch_fast(
                    group.iter().copied(),
                    viewport,
                    canvas,
                    width,
                    color,
                    window,
                );
            } else {
                painted &= paint_edge_batch(group, viewport, canvas, width, color, window);
            }
        }
    }
    painted
}

pub(crate) fn build_edge_batch(
    geometries: &[&EdgeGeometry],
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    width: Pixels,
) -> Result<(Option<Path>, usize), ()> {
    let mut builder = PathBuilder::stroke(width);
    let mut skipped = 0;
    let mut drew = false;
    for geometry in geometries {
        match append_edge(&mut builder, geometry, viewport, canvas) {
            Some(visible) => drew |= visible,
            None => skipped += 1,
        }
    }
    let path = if drew {
        Some(builder.build().map_err(|_| ())?)
    } else {
        None
    };
    Ok((path, skipped))
}

pub(crate) fn paint_edge_batch(
    geometries: &[&EdgeGeometry],
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) -> bool {
    match build_edge_batch(geometries, viewport, canvas, width) {
        Ok((path, skipped)) => {
            if let Some(path) = path {
                window.paint_path(path, color);
            }
            skipped == 0
        }
        Err(()) => false,
    }
}

fn in_canvas(canvas: Bounds<Pixels>, points: &[PixelPoint]) -> bool {
    let near = canvas.dilate(px(CANVAS_EDGE_MARGIN_PX));
    points.iter().any(|point| point.x >= near.left())
        && points.iter().any(|point| point.x <= near.right())
        && points.iter().any(|point| point.y >= near.top())
        && points.iter().any(|point| point.y <= near.bottom())
}

fn append_edge(
    builder: &mut PathBuilder,
    geometry: &EdgeGeometry,
    viewport: Viewport,
    canvas: Bounds<Pixels>,
) -> Option<bool> {
    let first = *geometry.points.first()?;
    if geometry.style == EdgeStyle::Dashed {
        return Some(append_dashed_edge(
            builder,
            &geometry.samples,
            viewport,
            canvas,
        ));
    }
    let screen = |point: Point| screen_point(point, viewport, canvas.origin);
    if !geometry.points.iter().all(|point| {
        let point = screen(*point);
        f32::from(point.x).is_finite() && f32::from(point.y).is_finite()
    }) {
        return None;
    }
    let mut cursor = screen(first);
    let mut pen_down = false;
    let mut drew = false;
    let mut segment = |points: &[PixelPoint], draw: &mut dyn FnMut(&mut PathBuilder)| {
        if in_canvas(canvas, points) {
            if !pen_down && let Some(start) = points.first() {
                builder.move_to(*start);
            }
            draw(builder);
            drew = true;
            pen_down = true;
        } else {
            pen_down = false;
        }
    };
    if geometry.style == EdgeStyle::Polyline {
        for point in geometry.points.iter().skip(1) {
            let end = screen(*point);
            segment(&[cursor, end], &mut |builder| builder.line_to(end));
            cursor = end;
        }
        return Some(drew);
    }
    let simplified = viewport.zoom < SIMPLIFY_BEZIER_MAX_ZOOM;
    for cubic in cubics(&geometry.points) {
        let [start, control_a, control_b, end] = cubic.map(screen);
        if simplified
            || (start.y == control_a.y && control_a.y == control_b.y && control_b.y == end.y)
        {
            segment(&[start, end], &mut |builder| builder.line_to(end));
        } else {
            segment(&[start, control_a, control_b, end], &mut |builder| {
                builder.cubic_bezier_to(end, control_a, control_b)
            });
        }
    }
    Some(drew)
}

fn append_dashed_edge(
    builder: &mut PathBuilder,
    samples: &[Point],
    viewport: Viewport,
    canvas: Bounds<Pixels>,
) -> bool {
    const DASH_LENGTH: f32 = 8.0;
    const GAP_LENGTH: f32 = 6.0;
    const MAX_DASH_SEGMENTS: usize = 4096;
    let Some(first) = samples.first() else {
        return false;
    };
    let mut cursor = screen_point(*first, viewport, canvas.origin);
    let mut pen_down = true;
    let mut remaining = DASH_LENGTH;
    let mut drew = false;
    let mut emitted = 0usize;
    for sample in samples.iter().skip(1) {
        if emitted >= MAX_DASH_SEGMENTS {
            break;
        }
        let target = screen_point(*sample, viewport, canvas.origin);
        let hidden = !in_canvas(canvas, &[cursor, target]);
        let dx = f32::from(target.x) - f32::from(cursor.x);
        let dy = f32::from(target.y) - f32::from(cursor.y);
        let length = dx.hypot(dy);
        if !length.is_finite() || length <= 0.0001 {
            cursor = target;
            continue;
        }
        let mut consumed = 0.0_f32;
        if hidden {
            consumed = length - length % (DASH_LENGTH + GAP_LENGTH);
        }
        while consumed < length && emitted < MAX_DASH_SEGMENTS {
            let step = remaining.min(length - consumed);
            if !step.is_finite() || step <= 0.0001 {
                break;
            }
            let next_consumed = consumed + step;
            if next_consumed <= consumed {
                break;
            }
            let start_ratio = consumed / length;
            let end_ratio = (next_consumed / length).min(1.0);
            let start = point(
                px(f32::from(cursor.x) + dx * start_ratio),
                px(f32::from(cursor.y) + dy * start_ratio),
            );
            let end = point(
                px(f32::from(cursor.x) + dx * end_ratio),
                px(f32::from(cursor.y) + dy * end_ratio),
            );
            if pen_down && !hidden {
                builder.move_to(start);
                builder.line_to(end);
                drew = true;
                emitted += 1;
            }
            consumed = next_consumed;
            remaining -= step;
            if remaining <= 0.0001 {
                pen_down = !pen_down;
                remaining = if pen_down { DASH_LENGTH } else { GAP_LENGTH };
            }
        }
        cursor = target;
    }
    drew
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PortEmphasis {
    #[default]
    Idle,
    Highlighted,
    Focused,
    Incompatible,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PortPaint {
    pub(crate) position: PixelPoint,
    pub(crate) port: PortRef,
    pub(crate) category: Option<Category>,
    pub(crate) emphasis: PortEmphasis,
}

pub(crate) const PORT_HIGHLIGHT_DIAMETER_PX: f32 = 9.0;
pub(crate) const PORT_HIGHLIGHT_STROKE_PX: f32 = 1.5;
pub(crate) const PORT_IDLE_OPACITY: f32 = 0.90;
pub(crate) const PORT_INCOMPATIBLE_OPACITY: f32 = 0.35;

pub(crate) fn port_diameter(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return 4.0;
    }
    (6.0 * zoom).clamp(4.0, 8.0)
}

pub(crate) fn port_drag_style(emphasis: PortEmphasis) -> (f32, f32, f32) {
    match emphasis {
        PortEmphasis::Idle => (0.0, 0.0, PORT_IDLE_OPACITY),
        PortEmphasis::Highlighted | PortEmphasis::Focused => {
            (PORT_HIGHLIGHT_DIAMETER_PX, PORT_HIGHLIGHT_STROKE_PX, 1.0)
        }
        PortEmphasis::Incompatible => (
            PORT_HIGHLIGHT_DIAMETER_PX,
            PORT_HIGHLIGHT_STROKE_PX,
            PORT_INCOMPATIBLE_OPACITY,
        ),
    }
}

pub(crate) fn port_color(port: &PortPaint, theme: &AppTheme) -> Hsla {
    match port.emphasis {
        PortEmphasis::Idle => theme.colors.canvas.port,
        PortEmphasis::Focused => theme.colors.canvas.edge_active,
        PortEmphasis::Highlighted | PortEmphasis::Incompatible => {
            port.category.map_or(theme.colors.canvas.port, |category| {
                theme.category(category)
            })
        }
    }
}

pub(crate) fn paint_ports(ports: &[PortPaint], zoom: f32, theme: &AppTheme, window: &mut Window) {
    let diameter = port_diameter(zoom);
    let radius = diameter / 2.0;
    for port in ports {
        let (highlight_diameter, stroke, opacity) = port_drag_style(port.emphasis);
        let color = port_color(port, theme);
        if highlight_diameter == 0.0 {
            let bounds = Bounds::new(
                point(port.position.x - px(radius), port.position.y - px(radius)),
                PixelSize::new(px(diameter), px(diameter)),
            );
            window.paint_quad(
                fill(bounds, color.opacity(PORT_IDLE_OPACITY)).corner_radii(px(diameter / 2.0)),
            );
            continue;
        }
        let ring = highlight_diameter / 2.0;
        let bounds = Bounds::new(
            point(port.position.x - px(ring), port.position.y - px(ring)),
            PixelSize::new(px(highlight_diameter), px(highlight_diameter)),
        );
        if port.emphasis != PortEmphasis::Incompatible {
            window.paint_quad(fill(bounds, theme.colors.surface.node).corner_radii(ring));
        }
        window.paint_quad(
            fill(bounds, transparent_black())
                .corner_radii(ring)
                .border_widths(px(stroke))
                .border_color(color.opacity(opacity)),
        );
    }
}

pub(crate) fn paint_edge_label_pill(
    bounds: Bounds<Pixels>,
    theme: &AppTheme,
    window: &mut Window,
) {
    window.paint_quad(
        fill(bounds, theme.colors.surface.raised)
            .corner_radii(Corners::all(theme.style.radius.sm))
            .border_widths(theme.style.border.width)
            .border_color(theme.colors.border.subtle),
    );
}

pub(crate) fn arc_sample(samples: &[Point], progress: f32) -> Option<Point> {
    if samples.len() < 2 || !progress.is_finite() {
        return samples.first().copied();
    }
    let lengths: Vec<f32> = samples
        .windows(2)
        .map(|pair| {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            (dx * dx + dy * dy).sqrt()
        })
        .collect();
    let total: f32 = lengths.iter().sum();
    if !total.is_finite() || total <= 0.0 {
        return samples.first().copied();
    }
    let target = progress.clamp(0.0, 1.0) * total;
    let mut travelled = 0.0;
    for (index, length) in lengths.iter().enumerate() {
        if *length <= 0.0 {
            continue;
        }
        if travelled + length >= target {
            let start = samples[index];
            let end = samples[index + 1];
            let t = (target - travelled) / length;
            return Some(Point::new(
                start.x + (end.x - start.x) * t,
                start.y + (end.y - start.y) * t,
            ));
        }
        travelled += length;
    }
    samples.last().copied()
}

pub(crate) fn paint_edge_glow(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    color: Hsla,
    elbows: bool,
    window: &mut Window,
) -> bool {
    let width = px(RUN_GLOW_WIDTH_PX);
    if elbows {
        paint_edge_batch_fast([geometry], viewport, canvas, width, color, window);
        return true;
    }
    paint_edge(geometry, viewport, canvas, width, color, window)
}

fn run_dot_center(geometry: &EdgeGeometry, progress: f32, elbows: bool) -> Option<Point> {
    if elbows {
        arc_sample(&geometry.elbow(), progress)
    } else {
        arc_sample(&geometry.samples, progress)
    }
}

pub(crate) fn paint_run_dot(
    geometry: &EdgeGeometry,
    progress: f32,
    viewport: Viewport,
    origin: PixelPoint,
    color: Hsla,
    elbows: bool,
    window: &mut Window,
) -> bool {
    let Some(sample) = run_dot_center(geometry, progress, elbows) else {
        return false;
    };
    let center = screen_point(sample, viewport, origin);
    let radius = RUN_DOT_DIAMETER_PX / 2.0;
    let bounds = Bounds::new(
        point(center.x - px(radius), center.y - px(radius)),
        PixelSize::new(px(RUN_DOT_DIAMETER_PX), px(RUN_DOT_DIAMETER_PX)),
    );
    window.paint_quad(fill(bounds, color).corner_radii(px(radius)));
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NodeFrameStyle {
    pub(crate) selected: bool,
    pub(crate) hovered: bool,
    pub(crate) category: Option<Category>,
}

pub(crate) fn paint_block(
    bounds: Bounds<Pixels>,
    color: Hsla,
    selected: bool,
    hovered: bool,
    zoom: f32,
    theme: &AppTheme,
    window: &mut Window,
) {
    let radius = px(f32::from(theme.style.radius.md) * zoom);
    let corners = Corners::all(radius);
    window.paint_quad(fill(bounds, color).corner_radii(corners));
    if selected {
        window.paint_quad(
            fill(bounds, transparent_black())
                .corner_radii(corners)
                .border_widths(px(SELECTION_OUTLINE_PX))
                .border_color(theme.colors.accent.default),
        );
    } else if hovered {
        window.paint_quad(
            fill(bounds, transparent_black())
                .corner_radii(corners)
                .border_widths(theme.style.border.width)
                .border_color(theme.border_strong()),
        );
    }
}

pub(crate) fn group_frames_by_color(
    frames: impl IntoIterator<Item = (Hsla, Bounds<Pixels>)>,
) -> FrameBatches {
    let mut batches = FrameBatches::new();
    for (color, frame) in frames {
        match batches.iter_mut().find(|(existing, _)| *existing == color) {
            Some((_, rects)) => rects.push(frame),
            None => batches.push((color, vec![frame])),
        }
    }
    batches
}

pub(crate) const FAR_ZOOM_SHADOW_THRESHOLD: f32 = 0.45;
pub(crate) const EDGE_LABEL_MIN_ZOOM: f32 = 0.45;
pub(crate) const FAR_ZOOM_PORT_THRESHOLD: f32 = 0.40;
const CANVAS_EDGE_MARGIN_PX: f32 = 16.0;
const ACTIVE_EDGE_GROUP: usize = 16;
pub(crate) const FAST_EDGE_COUNT_THRESHOLD: usize = 250;

pub(crate) fn active_edges_are_elbows(
    graph: &GraphData,
    selection: &Selection,
    presentation: &EdgePresentation,
    zoom: f32,
) -> bool {
    let card_edges: usize = selection
        .nodes()
        .iter()
        .map(|id| graph.edges_of_node(id).len())
        .sum();
    let direct_edges = selection.edges().len()
        + presentation.running_edges().len()
        + presentation.highlighted_edges().len();
    zoom < FAR_ZOOM_SHADOW_THRESHOLD && card_edges + direct_edges > FAST_EDGE_COUNT_THRESHOLD
}

pub(crate) fn edge_hit_detail(
    zoom: f32,
    active: bool,
    software_fast_batch: bool,
    uses_offscreen_canvas: bool,
) -> EdgeHitDetail {
    if uses_offscreen_canvas {
        return EdgeHitDetail::Full;
    }
    if !active && (zoom < FAR_ZOOM_SHADOW_THRESHOLD || software_fast_batch) {
        return EdgeHitDetail::OrthogonalFast;
    }
    if zoom < SIMPLIFY_BEZIER_MAX_ZOOM {
        return EdgeHitDetail::SimplifiedBezier;
    }
    EdgeHitDetail::Full
}

pub(crate) fn paint_edge_batch_fast<'a>(
    geometries: impl IntoIterator<Item = &'a EdgeGeometry>,
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let thickness = f32::from(width).max(1.0);
    let near = canvas.dilate(px(CANVAS_EDGE_MARGIN_PX));
    let mut parts = Vec::new();
    for geometry in geometries {
        let corners = geometry.elbow().map(|corner| {
            let corner = screen_point(corner, viewport, canvas.origin);
            (f32::from(corner.x), f32::from(corner.y))
        });
        parts.extend(corners.windows(2).filter_map(|pair| match pair {
            [start, end] => Some(ElbowPart::between(*start, *end)),
            _ => None,
        }));
    }
    let rects: Vec<Bounds<Pixels>> = merge_elbow_parts(parts)
        .into_iter()
        .map(|part| part.rect(thickness))
        .filter(|rect| rect.intersects(&near))
        .map(|rect| rect.intersect(&near))
        .collect();
    if rects.is_empty() {
        return;
    }
    let mut builder = batch_fill();
    for rect in &rects {
        builder.move_to(rect.origin);
        builder.line_to(rect.top_right());
        builder.line_to(rect.bottom_right());
        builder.line_to(rect.bottom_left());
        builder.close();
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
        return;
    }
    for rect in rects {
        window.paint_quad(fill(rect, color));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ElbowPart {
    is_level: bool,
    across: f32,
    start: f32,
    end: f32,
}

impl ElbowPart {
    fn between(from: (f32, f32), to: (f32, f32)) -> Self {
        let is_level = (to.0 - from.0).abs() >= (to.1 - from.1).abs();
        let (across, start, end) = if is_level {
            (from.1, from.0, to.0)
        } else {
            (from.0, from.1, to.1)
        };
        Self {
            is_level,
            across,
            start: start.min(end),
            end: start.max(end),
        }
    }

    fn rect(self, thickness: f32) -> Bounds<Pixels> {
        let band = px(self.across - thickness * 0.5);
        let start = px(self.start);
        let length = px((self.end - self.start).max(thickness));
        if self.is_level {
            Bounds::new(point(start, band), PixelSize::new(length, px(thickness)))
        } else {
            Bounds::new(point(band, start), PixelSize::new(px(thickness), length))
        }
    }
}

fn merge_elbow_parts(mut parts: Vec<ElbowPart>) -> Vec<ElbowPart> {
    parts.sort_unstable_by(|left, right| {
        left.is_level
            .cmp(&right.is_level)
            .then(left.across.total_cmp(&right.across))
            .then(left.start.total_cmp(&right.start))
    });
    parts.dedup_by(|next, last| {
        let joins = next.is_level == last.is_level
            && next.across == last.across
            && next.start <= last.end;
        if joins {
            last.end = last.end.max(next.end);
        }
        joins
    });
    parts
}

fn batch_fill() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }))
}

pub(crate) fn paint_node_frames_batched(
    frames: &[(Bounds<Pixels>, NodeFrameStyle)],
    zoom: f32,
    theme: &AppTheme,
    window: &mut Window,
) {
    if frames.is_empty() {
        return;
    }
    let radius = px(f32::from(theme.style.radius.md) * zoom);
    let corners = Corners::all(radius);
    if zoom >= FAR_ZOOM_SHADOW_THRESHOLD {
        let shadows = theme.shadow(Elevation::Node);
        for (bounds, _) in frames {
            window.paint_drop_shadows(*bounds, corners, &shadows);
        }
        let outline = px(SELECTION_OUTLINE_PX);
        let blur = px(f32::from(theme.style.elevation.node_blur).max(SELECTION_OUTLINE_PX * 2.0));
        let halo = gpui_kit::BoxShadow::new(px(0.0), px(0.0), theme.accent_glow())
            .blur_radius(blur)
            .spread_radius(outline);
        for (bounds, style) in frames {
            if style.selected {
                window.paint_drop_shadows(*bounds, corners, std::slice::from_ref(&halo));
            }
        }
    }
    let surface_color = theme.colors.surface.node;
    for (bounds, _) in frames {
        window.paint_quad(fill(*bounds, surface_color).corner_radii(corners));
    }
    for (bounds, style) in frames {
        if let Some(category) = style.category {
            let strip = Bounds::new(
                bounds.origin,
                PixelSize::new(bounds.size.width, px(NODE_STRIP_HEIGHT_PX)),
            );
            let top_corners = Corners {
                top_left: radius,
                top_right: radius,
                bottom_right: px(0.0),
                bottom_left: px(0.0),
            };
            window.paint_quad(fill(strip, theme.category(category)).corner_radii(top_corners));
        }
    }
    let default_border = theme.colors.border.default;
    let hover_border = theme.border_strong();
    let selected_border = theme.colors.accent.default;
    let default_width = theme.style.border.width;
    let selected_width = px(SELECTION_OUTLINE_PX);
    for (bounds, style) in frames {
        if style.selected {
            window.paint_quad(
                fill(*bounds, transparent_black())
                    .corner_radii(corners)
                    .border_widths(selected_width)
                    .border_color(selected_border),
            );
        } else {
            let border_color = if style.hovered {
                hover_border
            } else {
                default_border
            };
            window.paint_quad(
                fill(*bounds, transparent_black())
                    .corner_radii(corners)
                    .border_widths(default_width)
                    .border_color(border_color),
            );
        }
    }
}

pub(crate) fn paint_node_batches(
    frames: &FrameBatches,
    ports: &[PortPaint],
    zoom: f32,
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    let mut all_paths_built = true;
    for (color, bounds) in frames {
        let mut builder = batch_fill();
        for frame in bounds {
            builder.move_to(frame.origin);
            builder.line_to(frame.top_right());
            builder.line_to(frame.bottom_right());
            builder.line_to(frame.bottom_left());
            builder.close();
        }
        match builder.build() {
            Ok(path) => window.paint_path(path, *color),
            Err(_) => {
                all_paths_built = false;
                for frame in bounds {
                    window.paint_quad(fill(*frame, *color));
                }
            }
        }
    }
    if !ports.is_empty() && zoom >= FAR_ZOOM_PORT_THRESHOLD {
        paint_ports(ports, zoom, theme, window);
    }
    all_paths_built
}

pub(crate) fn paint_connection_preview(
    start: (Point, PortSide),
    end: (Point, PortSide),
    viewport: Viewport,
    canvas: Bounds<Pixels>,
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    let geometry = EdgeGeometry::compute(EdgeStyle::Bezier, start.0, start.1, end.0, end.1);
    paint_edge(
        &geometry,
        viewport,
        canvas,
        px(f32::from(theme.style.canvas.edge_active_width)),
        theme.colors.canvas.edge_active,
        window,
    )
}

pub(crate) fn paint_guides(
    guides: &[AlignmentGuide],
    viewport: Viewport,
    origin: PixelPoint,
    theme: &AppTheme,
    window: &mut Window,
) {
    for guide in guides {
        let start = screen_point(guide.start, viewport, origin);
        let end = screen_point(guide.end, viewport, origin);
        let (start, end) = match guide.axis {
            GuideAxis::Vertical => (
                point(px(f32::from(start.x).round()), start.y),
                point(px(f32::from(end.x).round()), end.y),
            ),
            GuideAxis::Horizontal => (
                point(start.x, px(f32::from(start.y).round())),
                point(end.x, px(f32::from(end.y).round())),
            ),
        };
        let mut builder = PathBuilder::stroke(px(GUIDE_WIDTH_PX));
        builder.move_to(start);
        builder.line_to(end);
        match builder.build() {
            Ok(path) => window.paint_path(path, theme.colors.accent.default),
            Err(error) => trace!(reason = ?error, "guide path skipped"),
        }
    }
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
    window.paint_quad(fill(bounds, theme.colors.accent.subtle));
    window.paint_quad(quad(
        bounds,
        0.0,
        transparent_black(),
        px(MARQUEE_OUTLINE_PX),
        theme.colors.accent.default,
        BorderStyle::Solid,
    ));
}

pub(crate) fn opposite_side(side: PortSide) -> PortSide {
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
    use crate::contracts::EdgeId;
    use crate::contracts::GraphNode;
    use crate::contracts::GraphPort;
    use crate::contracts::NodeId;
    use crate::contracts::PortId;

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
            vec![(muted, vec![first, third]), (success, vec![second])]
        );
    }

    fn stroke_of(quiet: bool, dimming: f32, length: f32) -> EdgeStroke {
        let tokens = theme::ThemeRegistry::with_builtins()
            .resolve(&theme::ThemePreference::default(), None)
            .style
            .canvas;
        let mut edge = GraphEdge::default();
        edge.quiet = quiet;
        edge.dimming = dimming;
        let geometry = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::default(),
            PortSide::Right,
            Point::new(length, 0.0),
            PortSide::Left,
        );
        resting_edge_stroke(&edge, &geometry, &tokens)
    }

    #[test]
    fn resting_edge_stroke_ranks_edges_and_dims_gradually() {
        let input = stroke_of(false, 0.0, 200.0);
        let quiet = stroke_of(true, 0.0, 200.0);
        assert_eq!(input.strength, 1.0);
        assert!(quiet.width < input.width);
        assert!(quiet.strength < input.strength);
        for quiet in [false, true] {
            let by_dimming = [0.0, 0.25, 0.5, 0.75, 1.0]
                .map(|dimming| stroke_of(quiet, dimming, 200.0).strength);
            assert!(by_dimming.is_sorted_by(|left, right| left > right));
        }
        for (quiet, dimming) in [(true, 0.0), (false, 0.1)] {
            let by_length = [900.0, 1600.0, 2100.0, 2700.0]
                .map(|length| stroke_of(quiet, dimming, length).strength);
            assert!(by_length.is_sorted_by(|left, right| left > right));
        }
        assert_eq!(
            stroke_of(false, 1.0, 9000.0).strength,
            stroke_of(false, 0.25, 2700.0).strength
        );
    }

    #[test]
    fn long_input_edge_of_a_single_consumer_keeps_full_strength() {
        assert_eq!(stroke_of(false, 0.0, 9000.0).strength, 1.0);
    }

    #[test]
    fn card_edges_get_thinner_as_their_number_grows() {
        assert_eq!(card_edge_width(1.5, 2.0, 1), 2.0);
        assert_eq!(card_edge_width(1.5, 2.0, 8), 2.0);
        assert!(card_edge_width(1.5, 2.0, 100) < 1.6);
        assert!(card_edge_width(1.5, 2.0, 100) > 1.5);
    }

    #[test]
    fn arrowheads_open_away_from_the_target_and_hide_at_far_zoom() {
        for base in arrow_base(PortSide::Left, 10.0) {
            assert_eq!(base.x, px(-10.0));
        }
        for base in arrow_base(PortSide::Right, 10.0) {
            assert_eq!(base.x, px(10.0));
        }
        for base in arrow_base(PortSide::Top, 10.0) {
            assert_eq!(base.y, px(-10.0));
        }
        for base in arrow_base(PortSide::Bottom, 10.0) {
            assert_eq!(base.y, px(10.0));
        }

        let geometry = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::default(),
            PortSide::Right,
            Point::new(300.0, 200.0),
            PortSide::Left,
        );
        let near = Viewport::default();
        let far = Viewport { zoom: 0.3, ..near };
        assert!(build_arrowheads([&geometry], near, PixelPoint::default()).is_some());
        assert!(build_arrowheads([&geometry], far, PixelPoint::default()).is_none());
    }

    #[test]
    fn far_zoom_fades_weak_edges_only() {
        assert_eq!(weak_edge_fade(1.0), 1.0);
        assert_eq!(weak_edge_fade(0.2), 0.0);
        assert_eq!(visible_edge_strength(1.0, 1.0, 0.0), 1.0);
        assert_eq!(visible_edge_strength(0.4, 1.0, 1.0), 0.4);
        assert!(visible_edge_strength(0.4, 1.0, 0.0) < 0.2);
        assert_eq!(focus_dim(false), 1.0);
        assert_eq!(focus_dim(true), DIMMED_EDGE_OPACITY);
    }

    fn window_canvas() -> Bounds<Pixels> {
        Bounds::new(PixelPoint::default(), PixelSize::new(px(800.0), px(600.0)))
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
        let mut far = viewport;
        far.zoom = SIMPLIFY_BEZIER_MAX_ZOOM * 0.5;
        let canvas = window_canvas();
        for (geometry, viewport) in [(&bezier, viewport), (&bezier, far), (&polyline, viewport)] {
            assert_eq!(
                append_edge(&mut builder, geometry, viewport, canvas),
                Some(true)
            );
        }
        assert!(builder.build().is_ok());
        polyline.points.clear();
        let mut builder = PathBuilder::stroke(px(1.0));
        assert_eq!(append_edge(&mut builder, &polyline, viewport, canvas), None);
    }

    #[test]
    fn edge_batch_skips_hidden_and_invalid_lines() {
        let line = |from: Point, to: Point| {
            EdgeGeometry::compute(EdgeStyle::Bezier, from, PortSide::Right, to, PortSide::Left)
        };
        let shown = line(Point::new(-5000.0, 40.0), Point::new(100.0, 50.0));
        let hidden = line(Point::new(0.0, 3000.0), Point::new(100.0, 3050.0));
        let invalid = line(Point::new(f32::NAN, 0.0), Point::new(100.0, 50.0));
        let build = |geometries: &[&EdgeGeometry]| {
            build_edge_batch(geometries, Viewport::default(), window_canvas(), px(2.0))
                .map(|(path, skipped)| (path.is_some(), skipped))
        };
        assert_eq!(build(&[&shown, &invalid, &hidden]), Ok((true, 1)));
        assert_eq!(build(&[&hidden]), Ok((false, 0)));
        assert_eq!(build(&[]), Ok((false, 0)));
    }

    #[test]
    fn active_edges_share_one_shape_for_drawing_run_dot_and_clicks() {
        let spokes = FAST_EDGE_COUNT_THRESHOLD + 1;
        let node = |id: String, x: f32, y: f32| {
            let mut node = GraphNode::default();
            node.id = NodeId::new(id);
            node.position = Point::new(x, y);
            node.size = Some(Size::new(100.0, 50.0));
            node.ports = [("in", PortSide::Left), ("out", PortSide::Right)]
                .map(|(id, side)| {
                    let mut port = GraphPort::default();
                    port.id = PortId::new(id);
                    port.side = side;
                    port
                })
                .to_vec();
            node
        };
        let mut nodes = vec![node("hub".to_owned(), 0.0, 0.0)];
        nodes.extend((0..spokes).map(|row| node(format!("spoke-{row}"), 600.0, row as f32 * 90.0)));
        let edges: Vec<GraphEdge> = (0..spokes)
            .map(|row| GraphEdge {
                id: EdgeId::new(format!("edge-{row}")),
                from: PortRef {
                    node: NodeId::new("hub"),
                    port: PortId::new("out"),
                },
                to: PortRef {
                    node: NodeId::new(format!("spoke-{row}")),
                    port: PortId::new("in"),
                },
                ..GraphEdge::default()
            })
            .collect();
        let graph = GraphData::new(nodes, edges);
        assert_eq!(graph.edge_count(), spokes);
        let presentation = EdgePresentation::new();
        let hub = Selection::new([NodeId::new("hub")], []);
        let spoke = Selection::new([NodeId::new("spoke-9")], []);
        let elbows =
            |selection: &Selection, zoom| active_edges_are_elbows(&graph, selection, &presentation, zoom);
        assert!(elbows(&hub, 0.2));
        assert!(!elbows(&hub, FAR_ZOOM_SHADOW_THRESHOLD));
        assert!(!elbows(&spoke, 0.2));

        let geometry = graph.edge_geometry(&EdgeId::new("edge-9")).expect("geometry");
        let distance = |elbows: bool| {
            let dot = run_dot_center(&geometry, 0.3, elbows).expect("run dot");
            let detail = edge_hit_detail(0.3, !elbows, false, false);
            geometry.distance_to_with_detail(dot, detail)
        };
        assert!(distance(true) < 0.01);
        assert!(distance(false) < 0.01);
        let on_curve = run_dot_center(&geometry, 0.3, false).expect("run dot");
        assert!(geometry.distance_to_with_detail(on_curve, EdgeHitDetail::OrthogonalFast) > 1.0);
    }

    #[test]
    fn elbow_parts_on_one_line_merge_only_where_they_overlap() {
        let level = |y, from, to| ElbowPart::between((from, y), (to, y));
        let upright = |x, from, to| ElbowPart::between((x, from), (x, to));
        assert_eq!(
            merge_elbow_parts(vec![
                level(5.0, 90.0, 40.0),
                upright(5.0, 0.0, 50.0),
                level(5.0, 0.0, 50.0),
                level(6.0, 0.0, 50.0),
                level(5.0, 20.0, 30.0),
                level(5.0, 95.0, 120.0),
                upright(5.0, 50.0, 70.0),
            ]),
            vec![
                upright(5.0, 0.0, 70.0),
                level(5.0, 0.0, 90.0),
                level(5.0, 95.0, 120.0),
                level(6.0, 0.0, 50.0),
            ]
        );
        assert_eq!(
            level(5.0, 10.0, 30.0).rect(2.0),
            Bounds::new(point(px(10.0), px(4.0)), PixelSize::new(px(20.0), px(2.0)))
        );
        assert_eq!(
            upright(5.0, 10.0, 30.0).rect(2.0),
            Bounds::new(point(px(4.0), px(10.0)), PixelSize::new(px(2.0), px(20.0)))
        );
    }

    #[test]
    fn port_diameter_clamps_and_drag_dimming_is_independent_of_zoom() {
        assert!(PORT_IDLE_OPACITY >= 0.85);
        assert!(PORT_IDLE_OPACITY > PORT_INCOMPATIBLE_OPACITY);
        assert_eq!(port_diameter(0.2), 4.0);
        assert_eq!(port_diameter(0.56), 4.0);
        assert_eq!(port_diameter(1.0), 6.0);
        assert_eq!(port_diameter(8.0), 8.0);
        assert_eq!(port_diameter(f32::NAN), 4.0);
        let (diameter, stroke, opacity) = port_drag_style(PortEmphasis::Incompatible);
        assert_eq!(diameter, PORT_HIGHLIGHT_DIAMETER_PX);
        assert_eq!(stroke, PORT_HIGHLIGHT_STROKE_PX);
        assert!((opacity - PORT_INCOMPATIBLE_OPACITY).abs() < f32::EPSILON);
        assert_eq!(
            port_drag_style(PortEmphasis::Highlighted),
            (PORT_HIGHLIGHT_DIAMETER_PX, PORT_HIGHLIGHT_STROKE_PX, 1.0)
        );
        assert_eq!(
            port_drag_style(PortEmphasis::Idle),
            (0.0, 0.0, PORT_IDLE_OPACITY)
        );
    }

    #[test]
    fn arc_distance_skips_zero_length_samples() {
        let samples = [
            Point::new(0.0, 0.0),
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
        ];
        assert_eq!(arc_sample(&samples, 0.0), Some(Point::new(0.0, 0.0)));
        let midpoint = arc_sample(&samples, 0.5).expect("midpoint");
        assert!(midpoint.x.is_finite() && midpoint.y.is_finite());
        assert!((midpoint.x - 5.0).abs() < 1e-4);
        assert!(midpoint.y.abs() < 1e-4);
        assert_eq!(arc_sample(&samples, 1.0), Some(Point::new(10.0, 0.0)));
        let zero = [Point::new(4.0, 4.0), Point::new(4.0, 4.0)];
        assert_eq!(arc_sample(&zero, 0.5), Some(Point::new(4.0, 4.0)));
        assert_eq!(arc_sample(&[], 0.5), None);
    }

    #[test]
    fn append_dashed_edge_terminates_and_caps_huge_or_overflowing_segments() {
        let viewport = Viewport::default();
        let mut builder = PathBuilder::stroke(px(1.0));
        let huge = [Point::new(0.0, 0.0), Point::new(1.0e8, 0.0)];
        assert!(append_dashed_edge(&mut builder, &huge, viewport, window_canvas()));
        assert!(builder.build().is_ok());

        let mut builder_overflow = PathBuilder::stroke(px(1.0));
        let overflowing = [Point::new(-1.0e20, 0.0), Point::new(1.0e20, 0.0)];
        append_dashed_edge(&mut builder_overflow, &overflowing, viewport, window_canvas());
        assert!(builder_overflow.build().is_ok());

        let mut builder_inf = PathBuilder::stroke(px(1.0));
        let non_finite = [Point::new(0.0, 0.0), Point::new(f32::INFINITY, 0.0)];
        assert!(!append_dashed_edge(
            &mut builder_inf,
            &non_finite,
            viewport,
            window_canvas()
        ));
    }
}
