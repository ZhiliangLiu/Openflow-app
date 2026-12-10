use std::time::Duration;

use gpui_kit::App;
use gpui_kit::Hsla;
use gpui_kit::Rgba;
use gpui_kit::Window;
use gpui_kit::base::motion::Easing;
use gpui_kit::base::motion::Interpolate;
use gpui_kit::base::motion::ReducedMotion;
use gpui_kit::base::motion::Spring;
use gpui_kit::base::motion::Transition;
use gpui_kit::base::motion::TransitionId;
use theme::AppTheme;
use theme::MotionTokens;
use theme::SpringTokens;

pub const SAVED_INDICATOR_HOLD: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionDuration {
    Instant,
    Fast,
    Normal,
    Emphasis,
    Slow,
}

impl MotionDuration {
    fn duration(self, motion: &MotionTokens) -> Duration {
        match self {
            Self::Instant => motion.instant,
            Self::Fast => motion.fast,
            Self::Normal => motion.normal,
            Self::Emphasis => motion.emphasis,
            Self::Slow => motion.slow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionEasing {
    Enter,
    Exit,
    Move,
    Linear,
}

impl MotionEasing {
    fn easing(self, motion: &MotionTokens) -> Easing {
        let curve = match self {
            Self::Enter => motion.easing_enter,
            Self::Exit => motion.easing_exit,
            Self::Move => motion.easing_move,
            Self::Linear => return Easing::Linear,
        };
        Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionChannel {
    Spatial,
    Opacity,
}

impl MotionChannel {
    fn reduced_motion(self) -> ReducedMotion {
        match self {
            Self::Spatial => ReducedMotion::Finish,
            Self::Opacity => ReducedMotion::Continue,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionSpring {
    Control,
    Move,
}

impl MotionSpring {
    fn tokens(self, motion: &MotionTokens) -> SpringTokens {
        match self {
            Self::Control => motion.spring_control,
            Self::Move => motion.spring_move,
        }
    }

    fn spring(self, motion: &MotionTokens) -> Spring {
        let tokens = self.tokens(motion);
        Spring::new(tokens.response)
            .try_with_damping(tokens.damping)
            .unwrap_or(Spring::new(tokens.response))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionPolicy {
    ambient_allowed: bool,
}

impl MotionPolicy {
    pub fn from_app(cx: &App) -> Self {
        Self {
            ambient_allowed: allows_ambient(cx),
        }
    }

    pub fn allows_ambient(&self) -> bool {
        self.ambient_allowed
    }
}

pub fn transition_policy(
    duration: MotionDuration,
    easing: MotionEasing,
    channel: MotionChannel,
    cx: &App,
) -> Transition {
    let motion = cx.global::<AppTheme>().style.motion;
    Transition::new(transition_duration(
        duration,
        channel,
        &motion,
        cx.reduce_motion(),
    ))
    .easing(easing.easing(&motion))
    .reduced_motion(channel.reduced_motion())
}

pub fn transition<T>(
    id: impl Into<TransitionId>,
    target: T,
    duration: MotionDuration,
    easing: MotionEasing,
    channel: MotionChannel,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: Interpolate + PartialEq + 'static,
{
    let policy = transition_policy(duration, easing, channel, cx);
    gpui_kit::base::motion::transition(id, target, policy, window, cx)
}

pub fn spring(
    id: impl Into<TransitionId>,
    target: f32,
    spring: MotionSpring,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let motion = cx.global::<AppTheme>().style.motion;
    gpui_kit::base::motion::spring(id, target, spring.spring(&motion), window, cx)
}

pub fn stagger_delay(index: usize, cx: &App) -> Duration {
    stagger_delay_for(index, &cx.global::<AppTheme>().style.motion)
}

pub fn allows_ambient(cx: &App) -> bool {
    !cx.reduce_motion() && cx.active_window().is_some()
}

pub fn mix(_theme: &AppTheme, from: Hsla, to: Hsla, factor: f32) -> Hsla {
    let factor = factor.clamp(0., 1.);
    if factor <= 0. {
        return from;
    }
    if factor >= 1. {
        return to;
    }
    let from: Rgba = from.into();
    let to: Rgba = to.into();
    Rgba {
        r: from.r + (to.r - from.r) * factor,
        g: from.g + (to.g - from.g) * factor,
        b: from.b + (to.b - from.b) * factor,
        a: from.a + (to.a - from.a) * factor,
    }
    .into()
}

fn transition_duration(
    duration: MotionDuration,
    channel: MotionChannel,
    motion: &MotionTokens,
    reduced_motion: bool,
) -> Duration {
    let duration = duration.duration(motion);
    match channel {
        MotionChannel::Spatial => duration,
        MotionChannel::Opacity if reduced_motion => duration.min(motion.fast),
        MotionChannel::Opacity => duration,
    }
}

fn stagger_delay_for(index: usize, motion: &MotionTokens) -> Duration {
    let item = index.min(motion.stagger_max_items.saturating_sub(1));
    motion
        .stagger_step
        .saturating_mul(u32::try_from(item).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::MotionChannel;
    use super::MotionDuration;
    use super::MotionEasing;
    use super::MotionSpring;
    use super::mix;
    use super::stagger_delay_for;
    use super::transition_duration;
    use gpui_kit::Rgba;
    use gpui_kit::base::motion::ReducedMotion;
    use std::time::Duration;
    use theme::MotionTokens;
    use theme::StyleTheme;
    use theme::StyleTokens;
    use theme::ThemePreference;
    use theme::ThemeRegistry;

    #[test]
    fn opacity_transition_under_reduced_motion_is_capped_at_fast() {
        let motion = MotionTokens::default();
        assert_eq!(
            transition_duration(MotionDuration::Slow, MotionChannel::Opacity, &motion, true),
            motion.fast
        );
        assert_eq!(
            transition_duration(
                MotionDuration::Emphasis,
                MotionChannel::Opacity,
                &motion,
                true
            ),
            motion.fast
        );
        assert_eq!(
            transition_duration(
                MotionDuration::Instant,
                MotionChannel::Opacity,
                &motion,
                true
            ),
            Duration::ZERO
        );
        assert_eq!(
            transition_duration(MotionDuration::Slow, MotionChannel::Opacity, &motion, false),
            motion.slow
        );
        assert_eq!(
            transition_duration(MotionDuration::Slow, MotionChannel::Spatial, &motion, true),
            motion.slow
        );
    }

    #[test]
    fn channels_select_their_reduced_motion_behavior() {
        assert_eq!(
            MotionChannel::Spatial.reduced_motion(),
            ReducedMotion::Finish
        );
        assert_eq!(
            MotionChannel::Opacity.reduced_motion(),
            ReducedMotion::Continue
        );
    }

    #[test]
    fn stagger_delay_clamps_at_the_last_staggered_item() {
        let motion = MotionTokens::default();
        assert_eq!(stagger_delay_for(0, &motion), Duration::ZERO);
        assert_eq!(stagger_delay_for(3, &motion), motion.stagger_step * 3);
        assert_eq!(
            stagger_delay_for(motion.stagger_max_items - 1, &motion),
            motion.stagger_step * 7
        );
        assert_eq!(
            stagger_delay_for(usize::MAX, &motion),
            motion.stagger_step * 7
        );
    }

    #[test]
    fn precision_and_tactile_motion_durations_differ() {
        let precision = MotionTokens::default();
        let tactile = StyleTokens::for_style(StyleTheme::Tactile).motion;
        for tier in [
            MotionDuration::Fast,
            MotionDuration::Normal,
            MotionDuration::Emphasis,
            MotionDuration::Slow,
        ] {
            assert!(
                tier.duration(&precision) < tier.duration(&tactile),
                "{tier:?}"
            );
        }
        assert_eq!(
            MotionDuration::Instant.duration(&precision),
            MotionDuration::Instant.duration(&tactile)
        );
    }

    #[test]
    fn easing_tokens_map_to_their_curves() {
        let motion = MotionTokens::default();
        assert_eq!(MotionEasing::Linear.easing(&motion).sample(0.25), 0.25);
        assert!(MotionEasing::Enter.easing(&motion).sample(0.5) > 0.5);
        assert!(MotionEasing::Exit.easing(&motion).sample(0.5) < 0.5);
        assert!(MotionEasing::Move.easing(&motion).sample(0.5) > 0.5);
    }

    #[test]
    fn mix_keeps_both_endpoints_and_clamps_the_factor() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let from = theme.colors.accent.default;
        let to = theme.colors.text.muted;
        assert_eq!(mix(&theme, from, to, 0.), from);
        assert_eq!(mix(&theme, from, to, 1.), to);
        assert_eq!(mix(&theme, from, to, -1.), from);
        assert_eq!(mix(&theme, from, to, 2.), to);
    }

    #[test]
    fn mix_interpolates_srgb_channels() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let from = theme.colors.accent.default;
        let to = theme.colors.surface.canvas;
        let from_rgba: Rgba = from.into();
        let to_rgba: Rgba = to.into();
        let middle: Rgba = mix(&theme, from, to, 0.5).into();
        assert!((middle.r - (from_rgba.r + to_rgba.r) / 2.).abs() < 1e-6);
        assert!((middle.g - (from_rgba.g + to_rgba.g) / 2.).abs() < 1e-6);
        assert!((middle.b - (from_rgba.b + to_rgba.b) / 2.).abs() < 1e-6);
        assert!((middle.a - (from_rgba.a + to_rgba.a) / 2.).abs() < 1e-6);
    }

    #[test]
    fn springs_match_the_style_tokens() {
        let motion = MotionTokens::default();
        let tactile = StyleTokens::for_style(StyleTheme::Tactile).motion;
        assert_eq!(MotionSpring::Control.tokens(&motion), motion.spring_control);
        assert_eq!(MotionSpring::Move.tokens(&motion), motion.spring_move);
        assert_eq!(
            MotionSpring::Control.tokens(&tactile),
            tactile.spring_control
        );
        assert_ne!(MotionSpring::Move.tokens(&tactile), motion.spring_move);
        assert!(MotionSpring::Control.spring(&motion).epsilon() > 0.);
    }
}
