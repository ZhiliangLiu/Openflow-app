use std::time::Duration;

use gpui_kit::base::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, App, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled,
    Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::typography;
use crate::motion;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
    Running,
}

impl StatusTone {
    pub fn color(self, theme: &AppTheme) -> Hsla {
        match self {
            Self::Neutral => theme.colors.text.muted,
            Self::Info => theme.colors.status.info,
            Self::Success => theme.colors.status.success,
            Self::Warning => theme.colors.status.warning,
            Self::Danger => theme.colors.status.danger,
            Self::Running => theme.colors.accent.default,
        }
    }

    fn pulse_duration(self, ambient_allowed: bool, slow: Duration) -> Option<Duration> {
        (self == Self::Running && ambient_allowed).then_some(slow * 4)
    }
}

#[derive(IntoElement)]
pub struct StatusDot {
    tone: StatusTone,
}

impl StatusDot {
    pub fn new(tone: StatusTone) -> Self {
        Self { tone }
    }
}

impl RenderOnce for StatusDot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let color = self.tone.color(theme);
        let dot = div()
            .size(px(6.))
            .flex_shrink_0()
            .rounded(theme.style.radius.full)
            .bg(color);
        let Some(duration) = self.tone.pulse_duration(
            window.is_window_active() && motion::allows_ambient(cx),
            theme.style.motion.slow,
        ) else {
            return dot.into_any_element();
        };
        dot.with_animation(
            "status-running-dot",
            Animation::new(duration),
            |dot, progress| {
                let phase = (progress * 4.).fract();
                let dip = (phase * std::f32::consts::PI).sin();
                dot.opacity(1. - 0.65 * dip)
            },
        )
        .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBadgeVariant {
    #[default]
    Dot,
    Soft,
}

#[derive(IntoElement)]
pub struct StatusBadge {
    tone: StatusTone,
    label: SharedString,
    variant: StatusBadgeVariant,
}

impl StatusBadge {
    pub fn new(tone: StatusTone, label: impl Into<SharedString>) -> Self {
        Self {
            tone,
            label: label.into(),
            variant: StatusBadgeVariant::default(),
        }
    }

    pub fn variant(mut self, variant: StatusBadgeVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl RenderOnce for StatusBadge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let color = self.tone.color(theme);
        let label = typography(
            div(),
            match self.variant {
                StatusBadgeVariant::Dot => TypographyRole::Caption,
                StatusBadgeVariant::Soft => TypographyRole::Tag,
            },
            size,
            cx,
        )
        .text_color(match self.variant {
            StatusBadgeVariant::Dot => theme.colors.text.secondary,
            StatusBadgeVariant::Soft => theme.colors.text.primary,
        })
        .child(self.label.clone());
        h_flex()
            .id((ElementId::from("status-badge"), self.label.clone()))
            .role(Role::Status)
            .aria_label(self.label)
            .items_center()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .when(self.variant == StatusBadgeVariant::Soft, |badge| {
                badge
                    .rounded(theme.style.radius.full)
                    .px(theme.style.size_metrics(size).tag_padding_x)
                    .bg(color.alpha(0.12))
            })
            .child(StatusDot::new(self.tone))
            .child(label)
    }
}

#[cfg(test)]
mod tests {
    use super::StatusTone;
    use theme::{ThemePreference, ThemeRegistry};

    #[test]
    fn only_running_status_pulses_when_ambient_motion_is_allowed() {
        let slow = theme::MotionTokens::default().slow;
        assert_eq!(
            StatusTone::Running.pulse_duration(true, slow),
            Some(slow * 4)
        );
        assert_eq!(StatusTone::Running.pulse_duration(false, slow), None);
        assert_eq!(StatusTone::Info.pulse_duration(true, slow), None);
    }

    #[test]
    fn running_uses_the_accent_and_neutral_uses_muted_text() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        assert_eq!(
            StatusTone::Running.color(&theme),
            theme.colors.accent.default
        );
        assert_eq!(StatusTone::Neutral.color(&theme), theme.colors.text.muted);
    }
}
