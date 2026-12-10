extern crate gpui_kit as gpui;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::motion::{Easing, ReducedMotion, Transition, transition};
use gpui_kit::prelude::FluentBuilder;
#[expect(
    clippy::disallowed_types,
    reason = "The celebration glow animates an accent-coloured drop shadow, and no AppTheme shadow helper accepts a runtime opacity."
)]
use gpui_kit::{
    AnyElement, App, Bounds, BoxShadow, Corners, ElementId, Global, Hsla, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, Size, Styled as _, Window, canvas, div, fill, point,
    px,
};
use theme::{AppTheme, Category, CubicBezier, MotionTokens};

pub const FIRST_PROJECT: &str = "canvas-first-project";
pub const FIRST_GENERATION: &str = "canvas-first-generation";

const CELEBRATION_SPACING: Duration = Duration::new(10, 0);
const BURST_COUNT: usize = 8;
const BURST_NEAR: f32 = 16.0;
const BURST_FAR: f32 = 28.0;

#[derive(Default)]
pub struct CelebrationGate {
    admitted: HashSet<ElementId>,
    last: Option<(ElementId, Instant)>,
}

impl Global for CelebrationGate {}

pub fn celebrate_first_generation(
    celebrated: bool,
    gate: &mut CelebrationGate,
    now: Instant,
) -> bool {
    if celebrated {
        return false;
    }
    gate.try_start(ElementId::Name(FIRST_GENERATION.into()), now)
}

impl CelebrationGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_start(&mut self, object: ElementId, now: Instant) -> bool {
        if self.admitted.contains(&object) {
            return false;
        }
        if let Some((_, last)) = &self.last {
            if now < *last {
                return false;
            }
            if now.duration_since(*last) < CELEBRATION_SPACING {
                return false;
            }
        }
        self.admitted.insert(object.clone());
        self.last = Some((object, now));
        true
    }

    pub fn trigger(object: impl Into<ElementId>, window: &Window, cx: &mut App) -> bool {
        if !window.is_window_active() {
            return false;
        }
        let now = cx.background_executor().now();
        if !cx.has_global::<Self>() {
            cx.set_global(Self::new());
        }
        cx.global_mut::<Self>().try_start(object.into(), now)
    }

    fn active(&self, object: &ElementId, now: Instant, total: Duration) -> Option<Instant> {
        let (last_object, started) = self.last.as_ref()?;
        if last_object != object || now < *started {
            return None;
        }
        (now.duration_since(*started) < total).then_some(*started)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CelebrationTier {
    Glow,
    Burst,
}

#[derive(IntoElement)]
pub struct Celebration {
    id: ElementId,
    tier: CelebrationTier,
    origin: Option<Point<Pixels>>,
    children: Vec<AnyElement>,
}

impl Celebration {
    pub fn glow(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            tier: CelebrationTier::Glow,
            origin: None,
            children: Vec::new(),
        }
    }

    pub fn burst(id: impl Into<ElementId>, origin: Point<Pixels>) -> Self {
        Self {
            id: id.into(),
            tier: CelebrationTier::Burst,
            origin: Some(origin),
            children: Vec::new(),
        }
    }
}

impl ParentElement for Celebration {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "The celebration glow animates an accent-coloured drop shadow, and no AppTheme shadow helper accepts a runtime opacity."
)]
impl RenderOnce for Celebration {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = cx.reduce_motion();
        let active_window = window.is_window_active();
        let (motion, glow_color, blur, spread) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.style.motion,
                theme.accent_glow(),
                theme.style.elevation.node_blur,
                theme.style.focus_ring_width(),
            )
        };
        let (card_radius, burst_radius, burst_size, burst_colors) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.style.radius.card,
                theme.style.radius.xs,
                theme.style.focus_ring_width() * 2.0,
                burst_palette(theme),
            )
        };

        let total = glow_total(&motion, reduced);
        let now = cx.background_executor().now();
        let admitted = cx
            .try_global::<CelebrationGate>()
            .and_then(|gate| gate.active(&self.id, now, total));
        let Some(started) = admitted else {
            return div().relative().children(self.children).into_any_element();
        };
        let elapsed = now.duration_since(started);
        let opacity = glow_opacity(elapsed, &motion, reduced);

        let driver_key = ElementId::NamedChild(
            Arc::new(ElementId::NamedChild(
                Arc::new(self.id.clone()),
                "celebration".into(),
            )),
            "driver".into(),
        );
        if active_window && elapsed < total {
            drive_frames(driver_key.clone(), total, elapsed, window, cx);
        }

        let glow_canvas = canvas(
            |_bounds, _window, _cx| (),
            move |bounds, _, window, _cx| {
                if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                    return;
                }
                let shadow = BoxShadow::new(px(0.), px(0.), glow_color.opacity(opacity))
                    .blur_radius(blur)
                    .spread_radius(spread);
                window.paint_drop_shadows(bounds, Corners::all(card_radius), &[shadow]);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let burst_canvas = (self.tier == CelebrationTier::Burst && !reduced)
            .then_some(self.origin)
            .flatten()
            .filter(|_| elapsed < motion.slow)
            .map(|origin| {
                let exit = easing(motion.easing_exit);
                let progress = exit.sample(
                    (elapsed.as_secs_f32() / motion.slow.as_secs_f32().max(f32::EPSILON))
                        .clamp(0.0, 1.0),
                );
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _, window, _cx| {
                        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                            return;
                        }
                        let center = bounds.origin + origin;
                        let half = burst_size * 0.5;
                        let corners = burst_radius.min(half);
                        for index in 0..BURST_COUNT {
                            let radius = BURST_NEAR
                                + (BURST_FAR - BURST_NEAR)
                                    * (index as f32 / (BURST_COUNT as f32 - 1.0));
                            let distance = px(radius * progress);
                            let angle = -std::f32::consts::FRAC_PI_2
                                + index as f32 * std::f32::consts::TAU / BURST_COUNT as f32;
                            let offset = point(distance * angle.cos(), distance * angle.sin());
                            let center = center + offset;
                            let origin = point(center.x - half, center.y - half);
                            let quad = fill(
                                Bounds::new(origin, Size::new(burst_size, burst_size)),
                                burst_colors[index % burst_colors.len()].opacity(1.0 - progress),
                            )
                            .corner_radii(corners);
                            window.paint_quad(quad);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            });

        div()
            .relative()
            .child(glow_canvas)
            .children(self.children)
            .when_some(burst_canvas, |wrapper, burst| wrapper.child(burst))
            .into_any_element()
    }
}

fn drive_frames(
    id: ElementId,
    total: Duration,
    elapsed: Duration,
    window: &mut Window,
    cx: &mut App,
) {
    #[derive(Clone, Copy)]
    struct CelebrationDriver {
        started: bool,
        remaining: Duration,
    }

    let driver = window.use_keyed_state(id.clone(), cx, |_, _| CelebrationDriver {
        started: false,
        remaining: total.saturating_sub(elapsed),
    });
    let state = *driver.read(cx);
    if !state.started {
        window.on_next_frame(move |_, cx| {
            driver.update(cx, |state, cx| {
                if !state.started {
                    state.started = true;
                    cx.notify();
                }
            });
        });
    }
    let target = if state.started { 1.0 } else { 0.0 };
    let policy = Transition::new(state.remaining)
        .easing(Easing::Linear)
        .reduced_motion(ReducedMotion::Continue);
    transition(
        ElementId::NamedChild(Arc::new(id), "playback".into()),
        target,
        policy,
        window,
        cx,
    );
}

fn glow_total(motion: &MotionTokens, reduced: bool) -> Duration {
    if reduced {
        motion.normal.min(motion.fast) + motion.slow.min(motion.fast)
    } else {
        motion.normal + motion.normal + motion.slow
    }
}

fn glow_opacity(elapsed: Duration, motion: &MotionTokens, reduced: bool) -> f32 {
    let enter = easing(motion.easing_enter);
    let exit = easing(motion.easing_exit);
    if reduced {
        let fade_in = motion.normal.min(motion.fast);
        let fade_out = motion.slow.min(motion.fast);
        let total = fade_in + fade_out;
        if elapsed >= total {
            return 0.0;
        }
        let seconds = elapsed.as_secs_f32();
        let in_seconds = fade_in.as_secs_f32().max(f32::EPSILON);
        if elapsed < fade_in {
            enter.sample(seconds / in_seconds).clamp(0.0, 1.0)
        } else {
            let out_seconds = fade_out.as_secs_f32().max(f32::EPSILON);
            (1.0 - exit.sample((seconds - in_seconds) / out_seconds)).clamp(0.0, 1.0)
        }
    } else {
        let total = glow_total(motion, false);
        if elapsed >= total {
            return 0.0;
        }
        let seconds = elapsed.as_secs_f32();
        let in_seconds = motion.normal.as_secs_f32().max(f32::EPSILON);
        let hold_until = (motion.normal + motion.normal).as_secs_f32();
        let out_seconds = motion.slow.as_secs_f32().max(f32::EPSILON);
        if elapsed < motion.normal {
            enter.sample(seconds / in_seconds).clamp(0.0, 1.0)
        } else if seconds < hold_until {
            1.0
        } else {
            (1.0 - exit.sample((seconds - hold_until) / out_seconds)).clamp(0.0, 1.0)
        }
    }
}

fn easing(curve: CubicBezier) -> Easing {
    Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or_default()
}

fn burst_palette(theme: &AppTheme) -> [Hsla; 6] {
    [
        theme.colors.accent.default,
        theme.category(Category::Language),
        theme.category(Category::Image),
        theme.category(Category::Video),
        theme.category(Category::Audio),
        theme.category(Category::Tool),
    ]
}

#[cfg(test)]
mod tests {
    use super::{CelebrationGate, celebrate_first_generation, glow_opacity, glow_total};
    use gpui_kit::ElementId;
    use std::time::{Duration, Instant};
    use theme::MotionTokens;

    fn object(name: &str) -> ElementId {
        ElementId::Name(name.into())
    }

    #[test]
    fn gate_admits_each_object_once() {
        let mut gate = CelebrationGate::new();
        let start = Instant::now();
        assert!(gate.try_start(object("project:1"), start));
        assert!(!gate.try_start(object("project:1"), start + Duration::from_secs(20)));
        assert!(gate.try_start(object("project:2"), start + Duration::from_secs(20)));
    }

    #[test]
    fn gate_enforces_global_ten_second_spacing() {
        let mut gate = CelebrationGate::new();
        let start = Instant::now();
        assert!(gate.try_start(object("project:1"), start));
        assert!(!gate.try_start(object("project:2"), start + Duration::from_millis(9_999)));
        assert!(gate.try_start(object("project:2"), start + Duration::from_secs(10)));
        assert!(!gate.try_start(object("project:3"), start + Duration::from_secs(9)));
    }

    #[test]
    fn rejected_object_can_be_retried() {
        let mut gate = CelebrationGate::new();
        let start = Instant::now();
        assert!(gate.try_start(object("project:1"), start));
        assert!(!gate.try_start(object("generation:1"), start + Duration::from_millis(9_999)));
        assert!(gate.try_start(object("generation:1"), start + Duration::from_secs(10)));
        assert!(!gate.try_start(object("generation:1"), start + Duration::from_secs(30)));
    }

    #[test]
    fn first_generation_particle_fires_once_across_gate_restarts() {
        let start = Instant::now();
        let mut gate = CelebrationGate::new();
        assert!(celebrate_first_generation(false, &mut gate, start));
        assert!(!celebrate_first_generation(
            false,
            &mut gate,
            start + Duration::from_secs(30)
        ));
        let mut restarted = CelebrationGate::new();
        assert!(!celebrate_first_generation(
            true,
            &mut restarted,
            start + Duration::from_secs(60)
        ));
        assert!(!celebrate_first_generation(
            true,
            &mut restarted,
            start + Duration::from_secs(120)
        ));
    }

    #[test]
    fn reduced_motion_uses_only_bounded_glow() {
        let motion = MotionTokens::default();
        let total = glow_total(&motion, true);
        assert_eq!(total, motion.fast + motion.fast);
        assert_eq!(glow_opacity(Duration::ZERO, &motion, true), 0.0);
        assert!(glow_opacity(motion.fast / 2, &motion, true) <= 1.0);
        assert_eq!(glow_opacity(total, &motion, true), 0.0);
        let midway_out = glow_opacity(motion.fast.mul_f32(1.5), &motion, true);
        assert!(
            midway_out > 0.0 && midway_out < 1.0,
            "reduced motion has no plateau"
        );
        for step in 0..=20 {
            let sample = glow_opacity(total.mul_f32(step as f32 / 20.0), &motion, true);
            assert!((0.0..=1.0).contains(&sample));
        }

        let normal_total = glow_total(&motion, false);
        assert_eq!(normal_total, motion.normal + motion.normal + motion.slow);
        assert_eq!(glow_opacity(Duration::ZERO, &motion, false), 0.0);
        assert_eq!(
            glow_opacity(motion.normal + motion.normal / 2, &motion, false),
            1.0
        );
        assert_eq!(glow_opacity(normal_total, &motion, false), 0.0);
        assert_eq!(
            glow_opacity(motion.normal + motion.normal, &motion, false),
            1.0,
            "a remount samples the absolute clock"
        );
    }
}
