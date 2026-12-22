use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{TestTextExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::rolling_number::{Swap, SwapFrame, animated_label};
use super::{scaled, typography};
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
    id: Option<ElementId>,
    tone: StatusTone,
    label: SharedString,
    variant: StatusBadgeVariant,
}

impl StatusBadge {
    pub fn new(tone: StatusTone, label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            tone,
            label: label.into(),
            variant: StatusBadgeVariant::default(),
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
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
        .test_text(self.label.clone())
        .child(self.label.clone());
        let badge = h_flex()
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
            .child(label);
        let prefix = match self.variant {
            StatusBadgeVariant::Dot => "status-badge-dot",
            StatusBadgeVariant::Soft => "status-badge-soft",
        };
        let id = self.id.unwrap_or_else(|| {
            ElementId::NamedChild(Arc::new(ElementId::from(prefix)), self.label.clone())
        });
        badge
            .id(id)
            .role(Role::Status)
            .aria_label(self.label)
            .test_support()
            .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct TextStateSwap {
    id: ElementId,
    text: SharedString,
    alternatives: Vec<SharedString>,
    color: Option<Hsla>,
}

impl TextStateSwap {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            alternatives: Vec::new(),
            color: None,
        }
    }

    pub fn reserve(
        mut self,
        alternatives: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.alternatives = alternatives.into_iter().map(Into::into).collect();
        self
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    fn layout(&self, state: &mut Swap<SharedString>, window: &Window, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let height = theme
            .style
            .typography(TypographyRole::Caption, size)
            .line_height;
        let distance = scaled(theme.style.motion.distance_short, cx) * 0.5;
        let mut frame = SwapFrame::new(false, window, cx);
        state.retarget(Some(self.text.clone()), distance, px(0.), &frame);
        let layers = state.sample(&mut frame);
        frame.request_next(window);
        typography(
            div()
                .id("text-state")
                .role(Role::Status)
                .aria_label(self.text.clone())
                .relative()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .h(scaled(height, cx))
                .whitespace_nowrap(),
            TypographyRole::Caption,
            size,
            cx,
        )
        .when_some(self.color, |label, color| label.text_color(color))
        .children(
            self.alternatives
                .iter()
                .chain(std::iter::once(&self.text))
                .map(|text| div().h_0().invisible().child(text.clone())),
        )
        .children(layers.into_iter().map(|(text, pose)| {
            div()
                .absolute()
                .left_0()
                .top(pose.offset)
                .opacity(pose.opacity)
                .child(text)
        }))
        .into_any_element()
    }
}

impl RenderOnce for TextStateSwap {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        animated_label(self.id.clone(), move |state, window, cx| {
            self.layout(state, window, cx)
        })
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
