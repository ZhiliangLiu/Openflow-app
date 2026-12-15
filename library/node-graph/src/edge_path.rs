use crate::contracts::{EdgeStyle, GraphPort, Point, PortSide, Rect, Size};

const SAMPLE_INTERVALS: usize = 24;
const MIN_CONTROL_EXTENT: f32 = 1.0;
const CONTROL_EXTENT_RATIO: f32 = 0.40;
const CORNER_RADIUS: f32 = 8.0;
const CORNER_KAPPA: f32 = 0.5522848;
const CORRIDOR_INSET: f32 = 12.0;
const LEVEL_CLEARANCE: f32 = 0.5;
const MIN_PIECE_LENGTH: f32 = 0.01;
const OBSTACLE_CLEARANCE: f32 = 20.0;
pub(crate) const OBSTACLE_BAND_PADDING: f32 = 18.0;
pub(crate) const OBSTACLE_SPAN_INSET: f32 = 4.0;
pub(crate) const FORWARD_SPAN_MIN_FOR_ARCH: f32 = 120.0;

pub(crate) fn port_anchor(node_position: Point, node_size: Size, port: &GraphPort) -> Point {
    let along = match port.side {
        PortSide::Left | PortSide::Right => node_size.height,
        PortSide::Top | PortSide::Bottom => node_size.width,
    };
    let offset = if port.offset_from_end {
        along - port.offset
    } else {
        port.offset
    };
    let offset = offset.clamp(0.0, along.max(0.0));
    match port.side {
        PortSide::Left => Point::new(node_position.x, node_position.y + offset),
        PortSide::Right => Point::new(node_position.x + node_size.width, node_position.y + offset),
        PortSide::Top => Point::new(node_position.x + offset, node_position.y),
        PortSide::Bottom => {
            Point::new(node_position.x + offset, node_position.y + node_size.height)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EdgeHitDetail {
    Full,
    SimplifiedBezier,
    OrthogonalFast,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeGeometry {
    pub(crate) style: EdgeStyle,
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
    pub(crate) points: Vec<Point>,
    pub(crate) samples: Vec<Point>,
    pub(crate) bounds: Rect,
}

impl EdgeGeometry {
    #[cfg(test)]
    pub(crate) fn compute(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
    ) -> EdgeGeometry {
        Self::compute_between(style, from, from_side, to, to_side, None, None)
    }

    pub(crate) fn compute_between(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
        from_rect: Option<Rect>,
        to_rect: Option<Rect>,
    ) -> EdgeGeometry {
        Self::compute_routed(
            style,
            from,
            from_side,
            to,
            to_side,
            from_rect,
            to_rect,
            &[],
            0.0,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "routed geometry accepts endpoint anchors and sides plus endpoint rects and obstacles"
    )]
    pub(crate) fn compute_routed(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
        from_rect: Option<Rect>,
        to_rect: Option<Rect>,
        obstacles: &[Rect],
        lane_offset: f32,
    ) -> EdgeGeometry {
        let points = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => bezier_points_routed(
                from,
                from_side,
                to,
                to_side,
                from_rect,
                to_rect,
                obstacles,
                lane_offset,
            ),
            EdgeStyle::Polyline => polyline_points(from, from_side, to),
        };
        let samples = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => bezier_samples(&points),
            EdgeStyle::Polyline => points.clone(),
        };
        let bounds = bounds_of(&points);
        EdgeGeometry {
            style,
            from,
            from_side,
            to,
            to_side,
            points,
            samples,
            bounds,
        }
    }

    pub(crate) fn distance_to(&self, point: Point) -> f32 {
        let Some(first) = self.samples.first() else {
            return f32::INFINITY;
        };
        if self.samples.len() == 1 {
            return point_distance(point, *first);
        }
        let mut best = f32::INFINITY;
        for pair in self.samples.windows(2) {
            if let [start, end] = pair {
                let distance = segment_distance(point, *start, *end);
                if distance < best {
                    best = distance;
                }
            }
        }
        best
    }

    pub(crate) fn distance_to_with_detail(&self, point: Point, detail: EdgeHitDetail) -> f32 {
        match detail {
            EdgeHitDetail::Full => self.distance_to(point),
            EdgeHitDetail::SimplifiedBezier => match self.style {
                EdgeStyle::Bezier => {
                    let Some(first) = self.points.first().copied() else {
                        return f32::INFINITY;
                    };
                    let mut previous = first;
                    let mut best = f32::INFINITY;
                    let mut index = 1;
                    let mut found_segment = false;
                    while self.points.len() >= index + 3 {
                        if let Some(end) = self.points.get(index + 2).copied() {
                            let distance = segment_distance(point, previous, end);
                            if distance < best {
                                best = distance;
                            }
                            previous = end;
                            found_segment = true;
                        }
                        index += 3;
                    }
                    if found_segment {
                        best
                    } else {
                        self.distance_to(point)
                    }
                }
                EdgeStyle::Dashed | EdgeStyle::Polyline => self.distance_to(point),
            },
            EdgeHitDetail::OrthogonalFast => {
                let (Some(start), Some(end)) = (self.samples.first().copied(), self.samples.last().copied()) else {
                    return f32::INFINITY;
                };
                let mid_x = (start.x + end.x) * 0.5;
                let elbow_first = Point::new(mid_x, start.y);
                let elbow_second = Point::new(mid_x, end.y);
                segment_distance(point, start, elbow_first)
                    .min(segment_distance(point, elbow_first, elbow_second))
                    .min(segment_distance(point, elbow_second, end))
            }
        }
    }

    pub(crate) fn midpoint(&self) -> Option<Point> {
        if self.samples.len() < 2 {
            return Some(Point::new(
                (self.from.x + self.to.x) / 2.0,
                (self.from.y + self.to.y) / 2.0,
            ));
        }
        let total: f32 = self
            .samples
            .windows(2)
            .map(|pair| {
                if let [start, end] = pair {
                    point_distance(*start, *end)
                } else {
                    0.0
                }
            })
            .sum();
        if !total.is_finite() || total <= 0.0 {
            return self.samples.first().copied();
        }
        let target = total * 0.5;
        let mut travelled = 0.0;
        for pair in self.samples.windows(2) {
            let [start, end] = pair else {
                continue;
            };
            let length = point_distance(*start, *end);
            if length <= 0.0 {
                continue;
            }
            if travelled + length >= target {
                let ratio = (target - travelled) / length;
                return Some(Point::new(
                    start.x + (end.x - start.x) * ratio,
                    start.y + (end.y - start.y) * ratio,
                ));
            }
            travelled += length;
        }
        self.samples.last().copied()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "routed bezier construction accepts endpoint anchors and sides plus obstacle context"
)]
fn bezier_points_routed(
    from: Point,
    from_side: PortSide,
    to: Point,
    to_side: PortSide,
    from_rect: Option<Rect>,
    to_rect: Option<Rect>,
    obstacles: &[Rect],
    lane_offset: f32,
) -> Vec<Point> {
    if from_side == PortSide::Right && to_side == PortSide::Left {
        let extent = control_extent(from, to);
        if to.x > from.x && extent <= to.x - from.x {
            if let Some(arch) = forward_corridor_arch(from, to, obstacles, lane_offset) {
                return arch;
            }
            let bow = if to.x - from.x > 260.0
                && (to.y - from.y).abs() < 36.0
                && lane_offset != 0.0
            {
                lane_offset * 0.5
            } else {
                0.0
            };
            return vec![
                from,
                Point::new(from.x + extent, from.y + bow),
                Point::new(to.x - extent, to.y + bow),
                to,
            ];
        }
        return detour_points(from, to, from_rect, to_rect);
    }
    vec![
        from,
        control_point(from, from_side, to),
        control_point(to, to_side, from),
        to,
    ]
}

fn forward_corridor_arch(
    from: Point,
    to: Point,
    obstacles: &[Rect],
    lane_offset: f32,
) -> Option<Vec<Point>> {
    if obstacles.is_empty() || to.x - from.x <= FORWARD_SPAN_MIN_FOR_ARCH {
        return None;
    }
    let band_top = from.y.min(to.y) - OBSTACLE_BAND_PADDING;
    let band_bottom = from.y.max(to.y) + OBSTACLE_BAND_PADDING;
    let span_left = from.x + OBSTACLE_SPAN_INSET;
    let span_right = to.x - OBSTACLE_SPAN_INSET;
    let mut union_top = f32::INFINITY;
    let mut union_bottom = f32::NEG_INFINITY;
    let mut union_left = f32::INFINITY;
    let mut union_right = f32::NEG_INFINITY;
    let mut found = false;
    for rect in obstacles {
        if rect.right() > span_left
            && rect.origin.x < span_right
            && rect.bottom() > band_top
            && rect.origin.y < band_bottom
        {
            union_top = union_top.min(rect.origin.y);
            union_bottom = union_bottom.max(rect.bottom());
            union_left = union_left.min(rect.origin.x);
            union_right = union_right.max(rect.right());
            found = true;
        }
    }
    if !found {
        return None;
    }
    let top_corridor = union_top - OBSTACLE_CLEARANCE - lane_offset.abs();
    let bottom_corridor = union_bottom + OBSTACLE_CLEARANCE + lane_offset.abs();
    let top_cost = (from.y - top_corridor).abs() + (to.y - top_corridor).abs();
    let bottom_cost = (from.y - bottom_corridor).abs() + (to.y - bottom_corridor).abs();
    let corridor_y = if top_cost <= bottom_cost {
        top_corridor
    } else {
        bottom_corridor
    };
    let entry_x = (union_left - 16.0).clamp(from.x + 24.0, to.x - 24.0);
    let exit_x = (union_right + 16.0).clamp(from.x + 24.0, to.x - 24.0);
    if exit_x > entry_x + 24.0 {
        let entry_dx = ((entry_x - from.x) * 0.5).clamp(12.0, 96.0);
        let exit_dx = ((to.x - exit_x) * 0.5).clamp(12.0, 96.0);
        let flat_third = (exit_x - entry_x) / 3.0;
        return Some(vec![
            from,
            Point::new(from.x + entry_dx, from.y),
            Point::new(entry_x - entry_dx, corridor_y),
            Point::new(entry_x, corridor_y),
            Point::new(entry_x + flat_third, corridor_y),
            Point::new(exit_x - flat_third, corridor_y),
            Point::new(exit_x, corridor_y),
            Point::new(exit_x + exit_dx, corridor_y),
            Point::new(to.x - exit_dx, to.y),
            to,
        ]);
    }
    let mid_x = (from.x + to.x) * 0.5;
    let half_span = (to.x - from.x) * 0.5;
    let lead = (half_span * 0.45).clamp(24.0, 140.0);
    let arch_lead = (half_span * 0.42).clamp(24.0, 140.0);
    Some(vec![
        from,
        Point::new(from.x + lead, from.y),
        Point::new(mid_x - arch_lead, corridor_y),
        Point::new(mid_x, corridor_y),
        Point::new(mid_x + arch_lead, corridor_y),
        Point::new(to.x - lead, to.y),
        to,
    ])
}

fn control_extent(from: Point, to: Point) -> f32 {
    let dx = (to.x - from.x).abs();
    let dy = to.y - from.y;
    (dx * 0.5)
        .max(CONTROL_EXTENT_RATIO * (dx * dx + dy * dy).sqrt())
        .max(MIN_CONTROL_EXTENT)
}

fn detour_points(
    from: Point,
    to: Point,
    from_rect: Option<Rect>,
    to_rect: Option<Rect>,
) -> Vec<Point> {
    let from_rect = from_rect.unwrap_or_else(|| Rect::new(from, Size::default()));
    let to_rect = to_rect.unwrap_or_else(|| Rect::new(to, Size::default()));
    if to.x > from.x {
        return forward_detour_points(from, to);
    }
    backward_detour_points(from, to, from_rect, to_rect)
}

fn forward_detour_points(from: Point, to: Point) -> Vec<Point> {
    let lead = (to.x - from.x) / 2.0;
    let vertices = [
        from,
        Point::new(from.x + lead, from.y),
        Point::new(from.x + lead, to.y),
        to,
    ];
    rounded_chain(&vertices, lead.min(CORNER_RADIUS))
}

fn backward_detour_points(from: Point, to: Point, from_rect: Rect, to_rect: Rect) -> Vec<Point> {
    let inner = (from.x + CORRIDOR_INSET, to.x - CORRIDOR_INSET);
    let outer = (
        from.x.max(to_rect.right()) + CORRIDOR_INSET,
        to.x.min(from_rect.origin.x) - CORRIDOR_INSET,
    );
    let top = from_rect.origin.y.min(to_rect.origin.y) - CORRIDOR_INSET;
    let bottom = from_rect.bottom().max(to_rect.bottom()) + CORRIDOR_INSET;
    let mut levels = vec![top, bottom];
    if from_rect.bottom() + LEVEL_CLEARANCE < to_rect.origin.y {
        levels.push((from_rect.bottom() + to_rect.origin.y) / 2.0);
    }
    if to_rect.bottom() + LEVEL_CLEARANCE < from_rect.origin.y {
        levels.push((to_rect.bottom() + from_rect.origin.y) / 2.0);
    }
    let mut best: Option<Vec<Point>> = None;
    let mut best_length = f32::INFINITY;
    for (exit_x, entry_x) in [inner, outer] {
        for level in &levels {
            let candidate = detour_vertices(from, to, exit_x, entry_x, *level);
            if !detour_clear(&candidate, from_rect, to_rect) {
                continue;
            }
            let length = polyline_length(&candidate);
            if length + MIN_PIECE_LENGTH < best_length {
                best = Some(candidate);
                best_length = length;
            }
        }
    }
    let vertices = match best {
        Some(vertices) => vertices,
        None => detour_vertices(from, to, outer.0, outer.1, top),
    };
    rounded_chain(&vertices, CORNER_RADIUS)
}

fn detour_vertices(from: Point, to: Point, exit_x: f32, entry_x: f32, level: f32) -> Vec<Point> {
    vec![
        from,
        Point::new(exit_x, from.y),
        Point::new(exit_x, level),
        Point::new(entry_x, level),
        Point::new(entry_x, to.y),
        to,
    ]
}

fn polyline_length(points: &[Point]) -> f32 {
    let mut length = 0.0;
    for pair in points.windows(2) {
        if let [start, end] = pair {
            length += point_distance(*start, *end);
        }
    }
    length
}

fn detour_clear(points: &[Point], from_rect: Rect, to_rect: Rect) -> bool {
    for pair in points.windows(2) {
        if let [start, end] = pair
            && (axis_aligned_segment_enters_rect(*start, *end, from_rect)
                || axis_aligned_segment_enters_rect(*start, *end, to_rect))
        {
            return false;
        }
    }
    true
}

fn axis_aligned_segment_enters_rect(start: Point, end: Point, rect: Rect) -> bool {
    let min_x = start.x.min(end.x);
    let max_x = start.x.max(end.x);
    let min_y = start.y.min(end.y);
    let max_y = start.y.max(end.y);
    max_x > rect.origin.x && min_x < rect.right() && max_y > rect.origin.y && min_y < rect.bottom()
}

fn rounded_chain(vertices: &[Point], limit: f32) -> Vec<Point> {
    let Some(first) = vertices.first() else {
        return Vec::new();
    };
    let mut points = vec![*first];
    let mut cursor = *first;
    for index in 1..vertices.len().saturating_sub(1) {
        let corner = vertices[index];
        let Some(previous) = index.checked_sub(1).and_then(|slot| vertices.get(slot)) else {
            return Vec::new();
        };
        let Some(next) = vertices.get(index + 1) else {
            return Vec::new();
        };
        let incoming = point_distance(*previous, corner);
        let outgoing = point_distance(corner, *next);
        let Some(incoming_direction) = unit_direction(*previous, corner) else {
            continue;
        };
        let Some(outgoing_direction) = unit_direction(corner, *next) else {
            continue;
        };
        let radius = limit.min(incoming * 0.5).min(outgoing * 0.5);
        if radius <= MIN_PIECE_LENGTH {
            push_straight(&mut points, cursor, corner);
            cursor = corner;
            continue;
        }
        let start = Point::new(
            corner.x - incoming_direction.x * radius,
            corner.y - incoming_direction.y * radius,
        );
        let end = Point::new(
            corner.x + outgoing_direction.x * radius,
            corner.y + outgoing_direction.y * radius,
        );
        push_straight(&mut points, cursor, start);
        let control_a = Point::new(
            start.x + incoming_direction.x * radius * CORNER_KAPPA,
            start.y + incoming_direction.y * radius * CORNER_KAPPA,
        );
        let control_b = Point::new(
            end.x - outgoing_direction.x * radius * CORNER_KAPPA,
            end.y - outgoing_direction.y * radius * CORNER_KAPPA,
        );
        points.push(control_a);
        points.push(control_b);
        points.push(end);
        cursor = end;
    }
    if let Some(last) = vertices.last() {
        push_straight(&mut points, cursor, *last);
    }
    points
}

fn push_straight(points: &mut Vec<Point>, start: Point, end: Point) {
    let control_a = Point::new(
        start.x + (end.x - start.x) / 3.0,
        start.y + (end.y - start.y) / 3.0,
    );
    let control_b = Point::new(
        start.x + (end.x - start.x) * 2.0 / 3.0,
        start.y + (end.y - start.y) * 2.0 / 3.0,
    );
    points.push(control_a);
    points.push(control_b);
    points.push(end);
}

fn unit_direction(start: Point, end: Point) -> Option<Point> {
    let length = point_distance(start, end);
    if length <= MIN_PIECE_LENGTH {
        return None;
    }
    Some(Point::new(
        (end.x - start.x) / length,
        (end.y - start.y) / length,
    ))
}

fn control_point(start: Point, side: PortSide, other: Point) -> Point {
    match side {
        PortSide::Left | PortSide::Right => Point::new((start.x + other.x) / 2.0, start.y),
        PortSide::Top | PortSide::Bottom => Point::new(start.x, (start.y + other.y) / 2.0),
    }
}

fn bezier_samples(points: &[Point]) -> Vec<Point> {
    let Some(start) = points.first() else {
        return points.to_vec();
    };
    let mut samples = vec![*start];
    let mut cursor = *start;
    let mut index = 1;
    while points.len() >= index + 3 {
        let Some(control_a) = points.get(index) else {
            break;
        };
        let Some(control_b) = points.get(index + 1) else {
            break;
        };
        let Some(end) = points.get(index + 2) else {
            break;
        };
        for step in 1..=SAMPLE_INTERVALS {
            let t = step as f32 / SAMPLE_INTERVALS as f32;
            samples.push(cubic_point(cursor, *control_a, *control_b, *end, t));
        }
        cursor = *end;
        index += 3;
    }
    samples
}

fn cubic_point(start: Point, control_a: Point, control_b: Point, end: Point, t: f32) -> Point {
    let inverse = 1.0 - t;
    let inverse_squared = inverse * inverse;
    let t_squared = t * t;
    Point::new(
        inverse_squared * inverse * start.x
            + 3.0 * inverse_squared * t * control_a.x
            + 3.0 * inverse * t_squared * control_b.x
            + t_squared * t * end.x,
        inverse_squared * inverse * start.y
            + 3.0 * inverse_squared * t * control_a.y
            + 3.0 * inverse * t_squared * control_b.y
            + t_squared * t * end.y,
    )
}

fn polyline_points(from: Point, from_side: PortSide, to: Point) -> Vec<Point> {
    match from_side {
        PortSide::Left | PortSide::Right => {
            let middle_x = (from.x + to.x) / 2.0;
            vec![
                from,
                Point::new(middle_x, from.y),
                Point::new(middle_x, to.y),
                to,
            ]
        }
        PortSide::Top | PortSide::Bottom => {
            let middle_y = (from.y + to.y) / 2.0;
            vec![
                from,
                Point::new(from.x, middle_y),
                Point::new(to.x, middle_y),
                to,
            ]
        }
    }
}

fn bounds_of(points: &[Point]) -> Rect {
    let Some(first) = points.first() else {
        return Rect::default();
    };
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Rect::from_corners(Point::new(min_x, min_y), Point::new(max_x, max_y))
}

fn point_distance(a: Point, b: Point) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}

fn segment_distance(point: Point, start: Point, end: Point) -> f32 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared == 0.0 {
        0.0
    } else {
        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    point_distance(point, Point::new(start.x + t * dx, start.y + t * dy))
}

#[cfg(test)]
const LEAD_RULE_RATIO: f32 = 0.40;

#[cfg(test)]
pub(crate) fn lead_rule_satisfied(geometry: &EdgeGeometry) -> bool {
    let Some(start) = geometry.samples.first() else {
        return false;
    };
    let Some(end) = geometry.samples.last() else {
        return false;
    };
    let endpoint_distance = point_distance(*start, *end);
    if endpoint_distance <= MIN_PIECE_LENGTH {
        return true;
    }
    let Some(first_control) = geometry.points.get(1) else {
        return false;
    };
    let Some(last_control) = geometry
        .points
        .len()
        .checked_sub(2)
        .and_then(|slot| geometry.points.get(slot))
    else {
        return false;
    };
    let required = endpoint_distance * LEAD_RULE_RATIO - MIN_PIECE_LENGTH;
    point_distance(*start, *first_control) >= required
        && point_distance(*last_control, *end) >= required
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

    fn inner_samples(geometry: &EdgeGeometry, rect: Rect) -> usize {
        geometry
            .samples
            .iter()
            .filter(|sample| {
                sample.x > rect.origin.x
                    && sample.x < rect.right()
                    && sample.y > rect.origin.y
                    && sample.y < rect.bottom()
            })
            .count()
    }

    fn assert_route_stays_clear(geometry: &EdgeGeometry, from: Rect, to: Rect) {
        assert_eq!(inner_samples(geometry, from), 0);
        assert_eq!(inner_samples(geometry, to), 0);
        let corridor = from.union(&to).inflate(CORRIDOR_INSET + 0.001);
        for sample in &geometry.samples {
            assert!(
                corridor.contains(*sample),
                "sample {sample:?} left the endpoint corridor {corridor:?}"
            );
        }
        let last = geometry.points.len() - 1;
        assert_close(geometry.points[1].y, geometry.points[0].y, 1e-4);
        assert_close(geometry.points[last - 1].y, geometry.points[last].y, 1e-4);
    }

    #[test]
    fn simple_bezier_controls_match_master() {
        let from = Point::new(0.0, 0.0);
        let to = Point::new(100.0, 50.0);
        let geometry =
            EdgeGeometry::compute(EdgeStyle::Bezier, from, PortSide::Right, to, PortSide::Left);
        assert_eq!(geometry.points.len(), 4);
        assert_eq!(geometry.points[0], from);
        assert_eq!(geometry.points[1], Point::new(50.0, 0.0));
        assert_eq!(geometry.points[2], Point::new(50.0, 50.0));
        assert_eq!(geometry.points[3], to);
        assert_eq!(geometry.samples.len(), 25);
        assert_eq!(geometry.samples.first(), Some(&from));
        assert_eq!(geometry.samples.last(), Some(&to));
    }

    #[test]
    fn forward_bezier_keeps_controls_off_the_cards() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(300.0, 40.0), Size::new(100.0, 50.0));
        let forward = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(300.0, 65.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_eq!(forward.points.len(), 4);
        assert_eq!(forward.points[0], Point::new(100.0, 25.0));
        assert_eq!(forward.points.last(), Some(&Point::new(300.0, 65.0)));
        assert_eq!(forward.points[1].y, 25.0);
        assert_eq!(forward.points[2].y, 65.0);
        assert!(forward.points[1].x > 100.0 && forward.points[2].x < 300.0);
        assert!(lead_rule_satisfied(&forward));
        assert_route_stays_clear(&forward, source, target);
        let midpoint = forward.samples[forward.samples.len() / 2];
        assert_close(forward.distance_to(midpoint), 0.0, 1e-3);
    }

    #[test]
    fn steep_forward_detour_stays_between_the_cards() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(110.0, 200.0), Size::new(100.0, 50.0));
        let geometry = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(110.0, 225.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert!(geometry.points.len() > 4);
        assert_route_stays_clear(&geometry, source, target);
        assert_close(geometry.bounds.origin.x, 100.0, 1e-3);
        assert_close(geometry.bounds.right(), 110.0, 1e-3);
    }

    #[test]
    fn backward_detour_stays_within_the_endpoint_corridor() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(-200.0, 40.0), Size::new(100.0, 50.0));
        let geometry = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(-200.0, 65.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert!(geometry.points.len() > 4);
        assert_route_stays_clear(&geometry, source, target);
        assert_close(geometry.bounds.origin.x, -212.0, 1e-3);
        assert_close(geometry.bounds.right(), 112.0, 1e-3);
        assert_close(geometry.bounds.origin.y, -12.0, 1e-3);
    }

    #[test]
    fn stacked_cards_route_through_the_vertical_gap() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(0.0, 200.0), Size::new(100.0, 50.0));
        let geometry = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(0.0, 225.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_route_stays_clear(&geometry, source, target);
        assert_close(geometry.bounds.origin.y, 25.0, 1e-3);
        assert_close(geometry.bounds.bottom(), 225.0, 1e-3);
        assert_close(geometry.bounds.origin.x, -12.0, 1e-3);
        assert_close(geometry.bounds.right(), 112.0, 1e-3);
        assert!(
            geometry
                .samples
                .iter()
                .any(|sample| (sample.y - 125.0).abs() < 0.5)
        );
    }

    #[test]
    fn backward_detour_takes_the_nearer_card_side() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 200.0));
        let target = Rect::new(Point::new(-300.0, 0.0), Size::new(100.0, 50.0));
        let near_bottom = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 190.0),
            PortSide::Right,
            Point::new(-300.0, 25.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_route_stays_clear(&near_bottom, source, target);
        assert_close(near_bottom.bounds.bottom(), 212.0, 1e-3);
        assert_close(near_bottom.bounds.origin.y, 25.0, 1e-3);

        let near_top = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 10.0),
            PortSide::Right,
            Point::new(-300.0, 25.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_route_stays_clear(&near_top, source, target);
        assert_close(near_top.bounds.origin.y, -12.0, 1e-3);
        assert_close(near_top.bounds.bottom(), 25.0, 1e-3);
    }

    #[test]
    fn overlapping_cards_route_around_the_outside() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 100.0));
        let target = Rect::new(Point::new(-50.0, 50.0), Size::new(100.0, 100.0));
        let geometry = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 50.0),
            PortSide::Right,
            Point::new(-50.0, 100.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_route_stays_clear(&geometry, source, target);
        assert_close(geometry.bounds.origin.y, -12.0, 1e-3);
        assert_close(geometry.bounds.bottom(), 100.0, 1e-3);
        assert_close(geometry.bounds.origin.x, -62.0, 1e-3);
        assert_close(geometry.bounds.right(), 112.0, 1e-3);
    }

    #[test]
    fn polyline_points_follow_source_side() {
        let horizontal = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 50.0),
            PortSide::Left,
        );
        assert_eq!(
            horizontal.points,
            vec![
                Point::new(0.0, 0.0),
                Point::new(50.0, 0.0),
                Point::new(50.0, 50.0),
                Point::new(100.0, 50.0),
            ]
        );
        let vertical = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(10.0, 10.0),
            PortSide::Top,
            Point::new(100.0, 50.0),
            PortSide::Bottom,
        );
        assert_eq!(
            vertical.points,
            vec![
                Point::new(10.0, 10.0),
                Point::new(10.0, 30.0),
                Point::new(100.0, 30.0),
                Point::new(100.0, 50.0),
            ]
        );
    }

    #[test]
    fn port_anchor_per_side() {
        let position = Point::new(10.0, 20.0);
        let size = Size::new(100.0, 50.0);
        let port = |side, offset_from_end| {
            let mut port = GraphPort::default();
            port.side = side;
            port.offset = 15.0;
            port.offset_from_end = offset_from_end;
            port
        };
        let cases = [
            (PortSide::Left, false, Point::new(10.0, 35.0)),
            (PortSide::Right, false, Point::new(110.0, 35.0)),
            (PortSide::Top, false, Point::new(25.0, 20.0)),
            (PortSide::Bottom, false, Point::new(25.0, 70.0)),
            (PortSide::Left, true, Point::new(10.0, 55.0)),
            (PortSide::Right, true, Point::new(110.0, 55.0)),
            (PortSide::Top, true, Point::new(95.0, 20.0)),
            (PortSide::Bottom, true, Point::new(95.0, 70.0)),
        ];
        for (side, from_end, expected) in cases {
            assert_eq!(port_anchor(position, size, &port(side, from_end)), expected);
        }
    }

    #[test]
    fn distance_to_path_respects_samples() {
        let geometry = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 0.0),
            PortSide::Left,
        );
        assert_close(geometry.distance_to(Point::new(25.0, 0.0)), 0.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(25.0, 10.0)), 10.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(120.0, 0.0)), 20.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(-5.0, 0.0)), 5.0, 1e-4);
    }

    #[test]
    fn midpoint_follows_arc_length_for_bezier_and_polyline() {
        let bezier = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 100.0),
            PortSide::Left,
        );
        let bezier_midpoint = bezier.midpoint().expect("bezier midpoint");
        assert_close(bezier_midpoint.x, 50.0, 1e-3);
        assert_close(bezier_midpoint.y, 50.0, 1e-3);

        let polyline = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 60.0),
            PortSide::Left,
        );
        let polyline_midpoint = polyline.midpoint().expect("polyline midpoint");
        assert_close(polyline_midpoint.x, 50.0, 1e-4);
        assert_close(polyline_midpoint.y, 30.0, 1e-4);
    }

    #[test]
    fn midpoint_uses_arc_length_not_endpoint_average_or_sample_index() {
        let geometry = EdgeGeometry {
            style: EdgeStyle::Bezier,
            from: Point::new(0.0, 0.0),
            from_side: PortSide::Right,
            to: Point::new(100.0, 10.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: vec![
                Point::new(0.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 10.0),
                Point::new(100.0, 10.0),
            ],
            bounds: Rect::from_corners(Point::new(0.0, 0.0), Point::new(100.0, 10.0)),
        };
        let midpoint = geometry.midpoint().expect("midpoint");
        assert_close(midpoint.x, 45.0, 1e-4);
        assert_close(midpoint.y, 10.0, 1e-4);
    }

    #[test]
    fn midpoint_falls_back_to_endpoint_average_without_samples() {
        let geometry = EdgeGeometry {
            style: EdgeStyle::Polyline,
            from: Point::new(10.0, 20.0),
            from_side: PortSide::Right,
            to: Point::new(30.0, 60.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: Vec::new(),
            bounds: Rect::default(),
        };
        let midpoint = geometry.midpoint().expect("fallback midpoint");
        assert_close(midpoint.x, 20.0, 1e-4);
        assert_close(midpoint.y, 40.0, 1e-4);

        let single = EdgeGeometry {
            samples: vec![Point::new(1.0, 2.0)],
            ..geometry
        };
        let single_midpoint = single.midpoint().expect("single sample midpoint");
        assert_close(single_midpoint.x, 20.0, 1e-4);
        assert_close(single_midpoint.y, 40.0, 1e-4);
    }

    #[test]
    fn midpoint_handles_zero_length_samples_without_nan() {
        let zero_length = EdgeGeometry {
            style: EdgeStyle::Polyline,
            from: Point::new(5.0, 6.0),
            from_side: PortSide::Right,
            to: Point::new(5.0, 6.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: vec![Point::new(5.0, 6.0), Point::new(5.0, 6.0)],
            bounds: Rect::default(),
        };
        let midpoint = zero_length.midpoint().expect("zero length midpoint");
        assert_eq!(midpoint, Point::new(5.0, 6.0));
        assert!(midpoint.x.is_finite() && midpoint.y.is_finite());
    }

    #[test]
    fn forward_corridor_arch_avoids_blocking_intermediate_nodes() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let blocker = Rect::new(Point::new(250.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(500.0, 100.0), Size::new(100.0, 80.0));
        let geometry = EdgeGeometry::compute_routed(
            EdgeStyle::Bezier,
            Point::new(100.0, 140.0),
            PortSide::Right,
            Point::new(500.0, 140.0),
            PortSide::Left,
            Some(source),
            Some(target),
            &[blocker],
            0.0,
        );
        assert!(geometry.points.len() >= 7);
        assert_eq!(inner_samples(&geometry, blocker), 0);
    }

    #[test]
    fn forward_corridor_arch_avoids_multiple_wide_blockers() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let blocker_a = Rect::new(Point::new(180.0, 100.0), Size::new(180.0, 80.0));
        let blocker_b = Rect::new(Point::new(720.0, 100.0), Size::new(180.0, 80.0));
        let target = Rect::new(Point::new(1020.0, 100.0), Size::new(100.0, 80.0));
        let geometry = EdgeGeometry::compute_routed(
            EdgeStyle::Bezier,
            Point::new(100.0, 140.0),
            PortSide::Right,
            Point::new(1020.0, 140.0),
            PortSide::Left,
            Some(source),
            Some(target),
            &[blocker_a, blocker_b],
            0.0,
        );
        assert_eq!(geometry.points.len(), 10);
        assert_eq!(geometry.points[2].y, geometry.points[3].y);
        assert_eq!(geometry.points[4].y, geometry.points[3].y);
        assert_eq!(geometry.points[6].y, geometry.points[7].y);
        assert_eq!(inner_samples(&geometry, blocker_a), 0);
        assert_eq!(inner_samples(&geometry, blocker_b), 0);
    }

    #[test]
    fn forward_corridor_arch_staggers_parallel_lanes() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let blocker = Rect::new(Point::new(250.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(500.0, 100.0), Size::new(100.0, 80.0));
        let lane_zero = EdgeGeometry::compute_routed(
            EdgeStyle::Bezier,
            Point::new(100.0, 140.0),
            PortSide::Right,
            Point::new(500.0, 140.0),
            PortSide::Left,
            Some(source),
            Some(target),
            &[blocker],
            0.0,
        );
        let lane_one = EdgeGeometry::compute_routed(
            EdgeStyle::Bezier,
            Point::new(100.0, 140.0),
            PortSide::Right,
            Point::new(500.0, 140.0),
            PortSide::Left,
            Some(source),
            Some(target),
            &[blocker],
            8.0,
        );
        assert_ne!(lane_zero.points[3].y, lane_one.points[3].y);
    }
}
