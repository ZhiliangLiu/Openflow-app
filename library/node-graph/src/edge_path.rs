use crate::contracts::{EdgeStyle, GraphPort, Point, PortSide, Rect, Size};

const MIN_SAMPLE_INTERVALS: usize = 24;
const MAX_SAMPLE_INTERVALS: usize = 64;
const SAMPLE_LENGTH: f32 = 32.0;
const HANDLE_RATIO: f32 = 0.5;
const MIN_HANDLE: f32 = 24.0;
const MAX_HANDLE: f32 = 240.0;
const CARD_CLEARANCE: f32 = 12.0;
const MAX_ROUTE_PASSES: usize = 4;
const ENDPOINT_STEP: f32 = 4.0;
const MAX_ENDPOINT_SPREAD: f32 = 24.0;
const PIECE_LENGTH: f32 = 160.0;
const MAX_PIECES: usize = 8;
const PIECE_SEGMENTS: usize = 12;
pub(crate) const ROUTE_REACH: f32 = 480.0;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeEnds {
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
}

impl EdgeEnds {
    pub(crate) fn attached(self, from_rect: Rect, to_rect: Rect) -> EdgeEnds {
        if self.from_side != PortSide::Right || self.to_side != PortSide::Left {
            return self;
        }
        let overlap =
            from_rect.right().min(to_rect.right()) - from_rect.origin.x.max(to_rect.origin.x);
        let narrower = from_rect.size.width.min(to_rect.size.width);
        if overlap > 0.0 && overlap * 2.0 >= narrower {
            if from_rect.bottom() <= to_rect.origin.y {
                return EdgeEnds {
                    from: Point::new(from_rect.center().x, from_rect.bottom()),
                    from_side: PortSide::Bottom,
                    to: Point::new(to_rect.center().x, to_rect.origin.y),
                    to_side: PortSide::Top,
                };
            }
            if to_rect.bottom() <= from_rect.origin.y {
                return EdgeEnds {
                    from: Point::new(from_rect.center().x, from_rect.origin.y),
                    from_side: PortSide::Top,
                    to: Point::new(to_rect.center().x, to_rect.bottom()),
                    to_side: PortSide::Bottom,
                };
            }
        } else if to_rect.right() <= from_rect.origin.x {
            return EdgeEnds {
                from: Point::new(from_rect.origin.x, self.from.y),
                from_side: PortSide::Left,
                to: Point::new(to_rect.right(), self.to.y),
                to_side: PortSide::Right,
            };
        }
        self
    }

    pub(crate) fn spread(
        self,
        from_rect: Rect,
        to_rect: Rect,
        from_offset: f32,
        to_offset: f32,
    ) -> EdgeEnds {
        EdgeEnds {
            from: slide_along_side(self.from, self.from_side, from_rect, from_offset),
            to: slide_along_side(self.to, self.to_side, to_rect, to_offset),
            ..self
        }
    }
}

fn slide_along_side(anchor: Point, side: PortSide, rect: Rect, offset: f32) -> Point {
    match side {
        PortSide::Left | PortSide::Right => Point::new(
            anchor.x,
            (anchor.y + offset).max(rect.origin.y).min(rect.bottom()),
        ),
        PortSide::Top | PortSide::Bottom => Point::new(
            (anchor.x + offset).max(rect.origin.x).min(rect.right()),
            anchor.y,
        ),
    }
}

pub(crate) fn position_on_side(anchor: Point, side: PortSide) -> f32 {
    match side {
        PortSide::Left | PortSide::Right => anchor.y,
        PortSide::Top | PortSide::Bottom => anchor.x,
    }
}

pub(crate) fn departure_slope(anchor: Point, side: PortSide, other: Point) -> f32 {
    let (along, across) = match side {
        PortSide::Left | PortSide::Right => (other.x - anchor.x, other.y - anchor.y),
        PortSide::Top | PortSide::Bottom => (other.y - anchor.y, other.x - anchor.x),
    };
    let handle = handle_length(along, across).max(1.0);
    across / (handle * handle)
}

pub(crate) fn endpoint_offset(
    anchor: Point,
    side: PortSide,
    rect: Rect,
    position: usize,
    count: usize,
) -> f32 {
    let gaps = count.saturating_sub(1) as f32;
    if gaps <= 0.0 {
        return 0.0;
    }
    let (start, length) = match side {
        PortSide::Left | PortSide::Right => (rect.origin.y, rect.size.height),
        PortSide::Top | PortSide::Bottom => (rect.origin.x, rect.size.width),
    };
    let total = (gaps * ENDPOINT_STEP).min(MAX_ENDPOINT_SPREAD).min(length);
    let anchor = position_on_side(anchor, side);
    let first = (anchor - total * 0.5)
        .min(start + length - total)
        .max(start);
    first - anchor + total * position as f32 / gaps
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
    pub(crate) obstacle_area: Option<Rect>,
}

impl EdgeGeometry {
    pub(crate) fn compute(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
    ) -> EdgeGeometry {
        let ends = EdgeEnds {
            from,
            from_side,
            to,
            to_side,
        };
        Self::routed(style, ends, |_, _| Vec::new())
    }

    pub(crate) fn routed(
        style: EdgeStyle,
        ends: EdgeEnds,
        obstacles_in: impl Fn(Rect, &dyn Fn(Rect) -> bool) -> Vec<Rect>,
    ) -> EdgeGeometry {
        let (points, obstacle_area) = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => route_curve(ends, obstacles_in),
            EdgeStyle::Polyline => (
                elbow_points(ends.from, ends.from_side, ends.to).to_vec(),
                None,
            ),
        };
        let samples = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => bezier_samples(&points),
            EdgeStyle::Polyline => points.clone(),
        };
        EdgeGeometry {
            style,
            from: ends.from,
            from_side: ends.from_side,
            to: ends.to,
            to_side: ends.to_side,
            bounds: bounds_of(&points),
            points,
            samples,
            obstacle_area,
        }
    }

    pub(crate) fn elbow(&self) -> [Point; 4] {
        elbow_points(self.from, self.from_side, self.to)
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
                let [start, elbow_first, elbow_second, end] = self.elbow();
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

fn handle_length(along: f32, across: f32) -> f32 {
    (along.abs() * HANDLE_RATIO)
        .max(MIN_HANDLE.min(along.hypot(across)))
        .min(MAX_HANDLE)
}

fn control_point(start: Point, side: PortSide, other: Point) -> Point {
    let along = other.x - start.x;
    let across = other.y - start.y;
    match side {
        PortSide::Left => Point::new(start.x - handle_length(along, across), start.y),
        PortSide::Right => Point::new(start.x + handle_length(along, across), start.y),
        PortSide::Top => Point::new(start.x, start.y - handle_length(across, along)),
        PortSide::Bottom => Point::new(start.x, start.y + handle_length(across, along)),
    }
}

#[derive(Clone, Copy)]
struct RouteFrame {
    vertical: bool,
    direction: f32,
}

impl RouteFrame {
    fn facing(ends: EdgeEnds) -> Option<RouteFrame> {
        let (vertical, direction) = match (ends.from_side, ends.to_side) {
            (PortSide::Right, PortSide::Left) => (false, 1.0),
            (PortSide::Left, PortSide::Right) => (false, -1.0),
            (PortSide::Bottom, PortSide::Top) => (true, 1.0),
            (PortSide::Top, PortSide::Bottom) => (true, -1.0),
            _ => return None,
        };
        let frame = RouteFrame {
            vertical,
            direction,
        };
        (frame.local(ends.to).x > frame.local(ends.from).x).then_some(frame)
    }

    fn local(self, point: Point) -> Point {
        if self.vertical {
            Point::new(point.y * self.direction, point.x)
        } else {
            Point::new(point.x * self.direction, point.y)
        }
    }

    fn world(self, point: Point) -> Point {
        if self.vertical {
            Point::new(point.y, point.x * self.direction)
        } else {
            Point::new(point.x * self.direction, point.y)
        }
    }

    fn local_rect(self, rect: Rect) -> Rect {
        Rect::from_corners(
            self.local(rect.origin),
            self.local(Point::new(rect.right(), rect.bottom())),
        )
    }

    fn world_rect(self, rect: Rect) -> Rect {
        Rect::from_corners(
            self.world(rect.origin),
            self.world(Point::new(rect.right(), rect.bottom())),
        )
    }
}

fn route_curve(
    ends: EdgeEnds,
    obstacles_in: impl Fn(Rect, &dyn Fn(Rect) -> bool) -> Vec<Rect>,
) -> (Vec<Point>, Option<Rect>) {
    let plain = [
        ends.from,
        control_point(ends.from, ends.from_side, ends.to),
        control_point(ends.to, ends.to_side, ends.from),
        ends.to,
    ];
    let Some(frame) = RouteFrame::facing(ends) else {
        return (plain.to_vec(), None);
    };
    let bounds = bounds_of(&plain);
    let outline = cubic_outline(plain);
    if obstacles_in(bounds, &|card| outline_enters_rect(&outline, card)).is_empty() {
        return (plain.to_vec(), Some(bounds));
    }
    let local_bounds = frame.local_rect(bounds);
    let search = Rect::from_corners(
        Point::new(local_bounds.origin.x, local_bounds.origin.y - ROUTE_REACH),
        Point::new(local_bounds.right(), local_bounds.bottom() + ROUTE_REACH),
    );
    let area = frame.world_rect(search);
    let cards: Vec<Rect> = obstacles_in(area, &|_| true)
        .into_iter()
        .map(|card| frame.local_rect(card))
        .collect();
    let points = bend_around_cards(plain.map(|point| frame.local(point)), &cards, search)
        .into_iter()
        .map(|point| frame.world(point))
        .collect();
    (points, Some(area))
}

#[derive(Clone, Copy)]
struct LevelRun {
    start: f32,
    end: f32,
    level: f32,
}

fn bend_around_cards(plain: [Point; 4], cards: &[Rect], search: Rect) -> Vec<Point> {
    let [from, .., to] = plain;
    let curve = bezier_samples(&plain);
    let mut best = plain.to_vec();
    let mut blocking = crossed_cards(&plain, cards);
    let mut fewest = blocking.len();
    for _ in 0..MAX_ROUTE_PASSES {
        let Some(runs) = level_runs(&curve, cards, &blocking, search) else {
            break;
        };
        let points = bent_points(from, to, &runs);
        let crossed = crossed_cards(&points, cards);
        if crossed.len() < fewest {
            fewest = crossed.len();
            best = points;
        }
        let known = blocking.len();
        for card in crossed {
            if !blocking.contains(&card) {
                blocking.push(card);
            }
        }
        if blocking.len() == known {
            break;
        }
    }
    best
}

fn level_runs(
    curve: &[Point],
    cards: &[Rect],
    blocking: &[usize],
    search: Rect,
) -> Option<Vec<LevelRun>> {
    let mut spans: Vec<(f32, f32)> = blocking
        .iter()
        .filter_map(|index| cards.get(*index))
        .map(|card| (card.origin.x, card.right()))
        .collect();
    spans.sort_by(|left, right| left.0.total_cmp(&right.0));
    merge_spans(spans, CARD_CLEARANCE * 2.0)
        .into_iter()
        .map(|(start, end)| {
            let mut closed: Vec<(f32, f32)> = cards
                .iter()
                .filter(|card| card.right() > start && card.origin.x < end)
                .map(|card| {
                    (
                        card.origin.y - CARD_CLEARANCE,
                        card.bottom() + CARD_CLEARANCE,
                    )
                })
                .collect();
            closed.sort_by(|left, right| left.0.total_cmp(&right.0));
            let wanted = level_at(curve, (start + end) * 0.5);
            let level = nearest_free_level(wanted, &merge_spans(closed, 0.0), search)?;
            Some(LevelRun { start, end, level })
        })
        .collect()
}

fn merge_spans(sorted: Vec<(f32, f32)>, minimum_gap: f32) -> Vec<(f32, f32)> {
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(sorted.len());
    for (start, end) in sorted {
        match merged.last_mut() {
            Some(last) if start - last.1 < minimum_gap || start <= last.1 => {
                last.1 = last.1.max(end);
            }
            _ => merged.push((start, end)),
        }
    }
    merged
}

fn nearest_free_level(wanted: f32, closed: &[(f32, f32)], search: Rect) -> Option<f32> {
    let Some((above, below)) = closed
        .iter()
        .copied()
        .find(|(start, end)| *start < wanted && wanted < *end)
    else {
        return Some(wanted);
    };
    [above, below]
        .into_iter()
        .filter(|level| *level >= search.origin.y && *level <= search.bottom())
        .min_by(|left, right| (left - wanted).abs().total_cmp(&(right - wanted).abs()))
}

fn level_at(curve: &[Point], along: f32) -> f32 {
    let mut level = curve.first().map_or(0.0, |point| point.y);
    for pair in curve.windows(2) {
        let [start, end] = pair else {
            continue;
        };
        if along <= start.x {
            break;
        }
        level = end.y;
        if along < end.x {
            return start.y + (end.y - start.y) * (along - start.x) / (end.x - start.x);
        }
    }
    level
}

fn bent_points(from: Point, to: Point, runs: &[LevelRun]) -> Vec<Point> {
    let lead = CARD_CLEARANCE.min((to.x - from.x) * 0.25);
    let first = from.x + lead;
    let last = to.x - lead;
    let mut points = vec![from];
    let mut cursor = from;
    for run in runs {
        let start = Point::new(run.start.max(first).min(last), run.level);
        let end = Point::new(run.end.max(first).min(last), run.level);
        push_curve(&mut points, cursor, start);
        if end.x > start.x {
            push_curve(&mut points, start, end);
        }
        cursor = end;
    }
    push_curve(&mut points, cursor, to);
    points
}

fn push_curve(points: &mut Vec<Point>, start: Point, end: Point) {
    let along = end.x - start.x;
    let handle = handle_length(along, end.y - start.y).min(along);
    points.push(Point::new(start.x + handle, start.y));
    points.push(Point::new(end.x - handle, end.y));
    points.push(end);
}

fn crossed_cards(points: &[Point], cards: &[Rect]) -> Vec<usize> {
    let pieces: Vec<(CubicOutline, Rect)> = cubics(points)
        .map(|cubic| (cubic_outline(cubic), bounds_of(&cubic)))
        .collect();
    cards
        .iter()
        .enumerate()
        .filter(|(_, card)| {
            pieces.iter().any(|(outline, bounds)| {
                bounds.intersects(card) && outline_enters_rect(outline, **card)
            })
        })
        .map(|(index, _)| index)
        .collect()
}

type CubicOutline = [Point; MIN_SAMPLE_INTERVALS + 1];

fn cubic_outline([start, control_a, control_b, end]: [Point; 4]) -> CubicOutline {
    std::array::from_fn(|step| {
        let t = step as f32 / MIN_SAMPLE_INTERVALS as f32;
        cubic_point(start, control_a, control_b, end, t)
    })
}

fn outline_enters_rect(outline: &CubicOutline, rect: Rect) -> bool {
    outline
        .iter()
        .zip(outline.iter().skip(1))
        .any(|(start, end)| segment_enters_rect(*start, *end, rect))
}

fn segment_enters_rect(start: Point, end: Point, rect: Rect) -> bool {
    if start.x.max(end.x) <= rect.origin.x
        || start.x.min(end.x) >= rect.right()
        || start.y.max(end.y) <= rect.origin.y
        || start.y.min(end.y) >= rect.bottom()
    {
        return false;
    }
    let side_of = |corner_x: f32, corner_y: f32| {
        (end.x - start.x) * (corner_y - start.y) - (end.y - start.y) * (corner_x - start.x)
    };
    let sides = [
        side_of(rect.origin.x, rect.origin.y),
        side_of(rect.right(), rect.origin.y),
        side_of(rect.origin.x, rect.bottom()),
        side_of(rect.right(), rect.bottom()),
    ];
    sides.iter().any(|side| *side > 0.0) && sides.iter().any(|side| *side < 0.0)
}

pub(crate) fn cubics(points: &[Point]) -> impl Iterator<Item = [Point; 4]> + '_ {
    (0..points.len().saturating_sub(1) / 3)
        .filter_map(move |index| points.get(index * 3..index * 3 + 4)?.try_into().ok())
}

pub(crate) fn cubic_pieces(cubic: [Point; 4]) -> impl Iterator<Item = [Point; 4]> {
    let count = piece_count(cubic);
    let mut rest = cubic;
    (0..count).map(move |index| {
        let remaining = count - index;
        if remaining == 1 {
            return rest;
        }
        let [start, control_a, control_b, end] = rest;
        let t = 1.0 / remaining as f32;
        let first = interpolate(start, control_a, t);
        let middle = interpolate(control_a, control_b, t);
        let last = interpolate(control_b, end, t);
        let first_middle = interpolate(first, middle, t);
        let middle_last = interpolate(middle, last, t);
        let join = interpolate(first_middle, middle_last, t);
        rest = [join, middle_last, last, end];
        [start, first, first_middle, join]
    })
}

pub(crate) fn piece_arc_length([start, control_a, control_b, end]: [Point; 4]) -> f32 {
    let mut previous = start;
    let mut length = 0.0;
    for step in 1..=PIECE_SEGMENTS {
        let t = step as f32 / PIECE_SEGMENTS as f32;
        let next = cubic_point(start, control_a, control_b, end, t);
        length += point_distance(previous, next);
        previous = next;
    }
    length
}

fn piece_count(cubic: [Point; 4]) -> usize {
    ((control_length(cubic) / PIECE_LENGTH).ceil() as usize).clamp(1, MAX_PIECES)
}

fn control_length([start, control_a, control_b, end]: [Point; 4]) -> f32 {
    point_distance(start, control_a)
        + point_distance(control_a, control_b)
        + point_distance(control_b, end)
}

fn interpolate(start: Point, end: Point, t: f32) -> Point {
    Point::new(
        start.x + (end.x - start.x) * t,
        start.y + (end.y - start.y) * t,
    )
}

fn bezier_samples(points: &[Point]) -> Vec<Point> {
    let mut samples: Vec<Point> = points.first().copied().into_iter().collect();
    for cubic in cubics(points) {
        let intervals = ((control_length(cubic) / SAMPLE_LENGTH).ceil() as usize)
            .clamp(MIN_SAMPLE_INTERVALS, MAX_SAMPLE_INTERVALS);
        let [start, control_a, control_b, end] = cubic;
        for step in 1..=intervals {
            let t = step as f32 / intervals as f32;
            samples.push(cubic_point(start, control_a, control_b, end, t));
        }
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

fn elbow_points(from: Point, from_side: PortSide, to: Point) -> [Point; 4] {
    match from_side {
        PortSide::Left | PortSide::Right => {
            let middle_x = (from.x + to.x) / 2.0;
            [
                from,
                Point::new(middle_x, from.y),
                Point::new(middle_x, to.y),
                to,
            ]
        }
        PortSide::Top | PortSide::Bottom => {
            let middle_y = (from.y + to.y) / 2.0;
            [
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

    fn curve(from: Point, to: Point) -> EdgeGeometry {
        EdgeGeometry::compute(EdgeStyle::Bezier, from, PortSide::Right, to, PortSide::Left)
    }

    fn routed_between_cards(source: Rect, target: Rect, cards: &[Rect]) -> EdgeGeometry {
        let ends = EdgeEnds {
            from: Point::new(source.right(), source.center().y),
            from_side: PortSide::Right,
            to: Point::new(target.origin.x, target.center().y),
            to_side: PortSide::Left,
        };
        EdgeGeometry::routed(
            EdgeStyle::Bezier,
            ends.attached(source, target),
            |area, accepts| {
                cards
                    .iter()
                    .copied()
                    .filter(|card| card.intersects(&area) && accepts(*card))
                    .collect()
            },
        )
    }

    fn assert_joins_are_smooth(geometry: &EdgeGeometry) {
        let pieces: Vec<[Point; 4]> = cubics(&geometry.points).collect();
        for pair in pieces.windows(2) {
            let incoming = Point::new(pair[0][3].x - pair[0][2].x, pair[0][3].y - pair[0][2].y);
            let outgoing = Point::new(pair[1][1].x - pair[1][0].x, pair[1][1].y - pair[1][0].y);
            let lengths = incoming.x.hypot(incoming.y) * outgoing.x.hypot(outgoing.y);
            assert!(lengths > 0.0);
            let cosine = (incoming.x * outgoing.x + incoming.y * outgoing.y) / lengths;
            assert_close(cosine, 1.0, 1e-3);
        }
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
    fn handles_grow_with_the_horizontal_distance_within_bounds() {
        let handle = |dx: f32| curve(Point::default(), Point::new(dx, 300.0)).points[1].x;
        assert_close(handle(10.0), MIN_HANDLE, 1e-4);
        assert_close(handle(200.0), 100.0, 1e-4);
        assert_close(handle(-200.0), 100.0, 1e-4);
        assert_close(handle(5000.0), MAX_HANDLE, 1e-4);
    }

    #[test]
    fn curve_shape_changes_continuously_while_an_end_moves() {
        let from = Point::new(0.0, 0.0);
        let mut previous = curve(from, Point::new(-600.0, 200.0));
        for step in -599..=900 {
            let current = curve(from, Point::new(step as f32, 200.0));
            assert_eq!(current.points.len(), 4);
            for (before, after) in previous.points.iter().zip(&current.points) {
                assert!(point_distance(*before, *after) <= 2.0);
            }
            previous = current;
        }
    }

    #[test]
    fn stacked_cards_link_their_facing_sides() {
        let upper = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let lower = Rect::new(Point::new(60.0, 160.0), Size::new(200.0, 100.0));
        let down = routed_between_cards(upper, lower, &[]);
        assert_eq!(
            (down.from_side, down.to_side),
            (PortSide::Bottom, PortSide::Top)
        );
        assert_eq!(down.from, Point::new(100.0, 100.0));
        assert_eq!(down.to, Point::new(160.0, 160.0));
        let up = routed_between_cards(lower, upper, &[]);
        assert_eq!(
            (up.from_side, up.to_side),
            (PortSide::Top, PortSide::Bottom)
        );
        assert_eq!(up.from, Point::new(160.0, 160.0));
        assert_eq!(up.to, Point::new(100.0, 100.0));
        for geometry in [&down, &up] {
            assert_eq!(geometry.points.len(), 4);
            assert_eq!(geometry.points[1].x, geometry.points[0].x);
            assert_eq!(geometry.points[2].x, geometry.points[3].x);
            assert!(geometry.bounds.origin.y >= 100.0 && geometry.bounds.bottom() <= 160.0);
        }
    }

    #[test]
    fn cards_overlapping_less_than_half_keep_their_ports() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let target = Rect::new(Point::new(101.0, 160.0), Size::new(200.0, 100.0));
        let geometry = routed_between_cards(source, target, &[]);
        assert_eq!(
            (geometry.from_side, geometry.to_side),
            (PortSide::Right, PortSide::Left)
        );
        assert_eq!(geometry.from, Point::new(200.0, 50.0));
        assert_eq!(geometry.to, Point::new(101.0, 210.0));
    }

    #[test]
    fn blocked_column_link_passes_beside_the_middle_card() {
        let upper = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let middle = Rect::new(Point::new(0.0, 160.0), Size::new(200.0, 100.0));
        let lower = Rect::new(Point::new(0.0, 320.0), Size::new(200.0, 100.0));
        let neighbor = Rect::new(Point::new(-210.0, 160.0), Size::new(200.0, 100.0));
        for (source, target) in [(upper, lower), (lower, upper)] {
            let geometry = routed_between_cards(source, target, &[middle, neighbor]);
            for card in [upper, middle, lower, neighbor] {
                assert_eq!(inner_samples(&geometry, card), 0);
            }
            assert!(geometry.bounds.right() > middle.right());
            assert_joins_are_smooth(&geometry);
        }
    }

    #[test]
    fn backward_link_uses_the_facing_sides_at_port_height() {
        let source = Rect::new(Point::new(600.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(0.0, 200.0), Size::new(100.0, 80.0));
        let geometry = routed_between_cards(source, target, &[]);
        assert_eq!(
            (geometry.from_side, geometry.to_side),
            (PortSide::Left, PortSide::Right)
        );
        assert_eq!(geometry.from, Point::new(600.0, 25.0));
        assert_eq!(geometry.to, Point::new(100.0, 240.0));
        assert_eq!(geometry.points[1].y, 25.0);
        assert_eq!(geometry.points[2].y, 240.0);
        assert_eq!(geometry.bounds.origin.x, 100.0);
        assert_eq!(geometry.bounds.right(), 600.0);
    }

    #[test]
    fn unobstructed_curve_ignores_cards_it_does_not_cross() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(600.0, 400.0), Size::new(100.0, 50.0));
        let corner = Rect::new(Point::new(450.0, 40.0), Size::new(100.0, 50.0));
        let geometry = routed_between_cards(source, target, &[corner]);
        assert_eq!(geometry.points.len(), 4);
        assert_eq!(geometry.obstacle_area, Some(geometry.bounds));
    }

    #[test]
    fn blocked_curve_uses_the_gap_between_two_rows() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(900.0, 100.0), Size::new(100.0, 80.0));
        let cards = [
            Rect::new(Point::new(300.0, 60.0), Size::new(200.0, 100.0)),
            Rect::new(Point::new(320.0, 200.0), Size::new(200.0, 400.0)),
            Rect::new(Point::new(650.0, 150.0), Size::new(100.0, 200.0)),
        ];
        let geometry = routed_between_cards(source, target, &cards);
        assert!(geometry.points.len() > 4);
        for card in cards {
            assert_eq!(inner_samples(&geometry, card), 0);
        }
        assert!(geometry.bounds.origin.y > 60.0);
        assert!(geometry.bounds.bottom() < 200.0);
        assert_joins_are_smooth(&geometry);
    }

    #[test]
    fn curve_without_a_free_gap_stays_plain() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(600.0, 100.0), Size::new(100.0, 80.0));
        let wall = Rect::new(Point::new(300.0, -5000.0), Size::new(100.0, 10000.0));
        let geometry = routed_between_cards(source, target, &[wall]);
        assert_eq!(geometry.points.len(), 4);
    }

    #[test]
    fn endpoint_offsets_stay_near_the_port_and_on_the_card() {
        let rect = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let offsets = |anchor: Point, count: usize| -> Vec<f32> {
            (0..count)
                .map(|position| endpoint_offset(anchor, PortSide::Right, rect, position, count))
                .collect()
        };
        assert_eq!(offsets(Point::new(200.0, 50.0), 1), vec![0.0]);
        assert_eq!(offsets(Point::new(200.0, 50.0), 3), vec![-4.0, 0.0, 4.0]);
        assert_eq!(offsets(Point::new(200.0, 0.0), 3), vec![0.0, 4.0, 8.0]);
        let crowded = offsets(Point::new(200.0, 100.0), 30);
        assert!(crowded.windows(2).all(|pair| pair[0] < pair[1]));
        assert_close(crowded[0], -MAX_ENDPOINT_SPREAD, 1e-3);
        assert_close(crowded[29], 0.0, 1e-3);
    }

    #[test]
    fn cubic_pieces_follow_the_curve_and_stay_bounded() {
        for length in [1.0, 200.0, 900.0, 1.0e7] {
            let cubic = [
                Point::new(0.0, 0.0),
                Point::new(length * 0.5, 0.0),
                Point::new(length * 0.5, length * 0.3),
                Point::new(length, length * 0.3),
            ];
            let pieces: Vec<[Point; 4]> = cubic_pieces(cubic).collect();
            assert!((1..=MAX_PIECES).contains(&pieces.len()));
            assert_eq!(pieces[0][0], cubic[0]);
            assert_eq!(pieces[pieces.len() - 1][3], cubic[3]);
            for pair in pieces.windows(2) {
                assert_eq!(pair[0][3], pair[1][0]);
            }
            for (index, piece) in pieces.iter().enumerate() {
                let [start, control_a, control_b, end] = *piece;
                let actual = cubic_point(start, control_a, control_b, end, 0.5);
                let t = (index as f32 + 0.5) / pieces.len() as f32;
                let expected = cubic_point(cubic[0], cubic[1], cubic[2], cubic[3], t);
                assert!(point_distance(actual, expected) <= length * 1e-4);
            }
        }
        let short = [0.0, 40.0, 60.0, 100.0].map(|x| Point::new(x, 0.0));
        assert_eq!(cubic_pieces(short).count(), 1);
    }

    #[test]
    fn fast_hit_detail_follows_the_vertical_elbow() {
        let geometry = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Bottom,
            Point::new(80.0, 100.0),
            PortSide::Top,
        );
        let distance = |x, y| {
            geometry.distance_to_with_detail(Point::new(x, y), EdgeHitDetail::OrthogonalFast)
        };
        assert_close(distance(40.0, 50.0), 0.0, 1e-4);
        assert_close(distance(0.0, 25.0), 0.0, 1e-4);
        assert!(distance(40.0, 0.0) > 30.0);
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
            obstacle_area: None,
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
            obstacle_area: None,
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
            obstacle_area: None,
        };
        let midpoint = zero_length.midpoint().expect("zero length midpoint");
        assert_eq!(midpoint, Point::new(5.0, 6.0));
        assert!(midpoint.x.is_finite() && midpoint.y.is_finite());
    }
}
