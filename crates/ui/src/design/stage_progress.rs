use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, relative,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::action_state::role_text;
use crate::motion::{self, MotionSpring};

#[derive(Clone, Copy, Debug, PartialEq)]
struct StageSegment {
    fill: f32,
    failed: bool,
}

fn finite_progress(progress: Option<f32>) -> f32 {
    progress
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0., 1.))
        .unwrap_or(0.)
}

fn stage_segments(
    stages: usize,
    current: usize,
    progress: Option<f32>,
    failed: Option<usize>,
) -> Vec<StageSegment> {
    let mut segments = vec![
        StageSegment {
            fill: 0.,
            failed: false,
        };
        stages
    ];
    if let Some(failed) = failed.filter(|index| *index < stages) {
        for (index, segment) in segments.iter_mut().enumerate() {
            if index < failed {
                segment.fill = 1.;
            } else if index == failed {
                segment.fill = 1.;
                segment.failed = true;
            }
        }
        return segments;
    }
    let effective = current.min(stages);
    let fraction = finite_progress(progress);
    for (index, segment) in segments.iter_mut().enumerate() {
        segment.fill = if index < effective {
            1.
        } else if index == effective {
            fraction
        } else {
            0.
        };
    }
    segments
}

fn display_index(stages: usize, current: usize, failed: Option<usize>) -> Option<usize> {
    if stages == 0 {
        return None;
    }
    match failed.filter(|index| *index < stages) {
        Some(index) => Some(index),
        None => Some(current.min(stages - 1)),
    }
}

fn whole_progress(
    stages: usize,
    current: usize,
    progress: Option<f32>,
    failed: Option<usize>,
) -> Option<f32> {
    if stages == 0 || failed.is_some_and(|index| index < stages) {
        return None;
    }
    if current >= stages {
        return Some(1.);
    }
    let fraction = progress.filter(|value| value.is_finite())?;
    Some((current as f32 + fraction.clamp(0., 1.)) / stages as f32)
}

#[derive(IntoElement)]
pub struct StageProgress {
    id: ElementId,
    stages: Vec<SharedString>,
    current: usize,
    progress: Option<f32>,
    failed: Option<usize>,
}

impl StageProgress {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            stages: Vec::new(),
            current: 0,
            progress: None,
            failed: None,
        }
    }

    pub fn stages(mut self, stages: Vec<SharedString>) -> Self {
        self.stages = stages;
        self
    }

    pub fn current(mut self, index: usize, progress: Option<f32>) -> Self {
        self.current = index;
        self.progress = progress;
        self
    }

    pub fn failed(mut self, index: Option<usize>) -> Self {
        self.failed = index;
        self
    }
}

impl RenderOnce for StageProgress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let ring = theme.style.focus_ring_width();
        let bar = ring * 2.;
        let total = self.stages.len();
        let failed = self.failed.filter(|index| *index < total);
        let segments = stage_segments(total, self.current, self.progress, failed);
        if segments.is_empty() {
            return v_flex().w_full().min_w_0();
        }
        let display = display_index(total, self.current, failed).unwrap_or(total.saturating_sub(1));
        let label = self.stages.get(display).cloned().unwrap_or_default();
        let count = t!(
            "shell.progress.stage_count",
            current = display + 1,
            total = total
        )
        .into_owned();
        let accessible = whole_progress(total, self.current, self.progress, failed);
        let caption_color = theme.colors.text.secondary;
        let metadata_color = theme.colors.text.muted;
        let track_color = theme.colors.state.pressed;
        let accent = theme.colors.accent.default;
        let danger = theme.colors.status.danger;
        let radius = theme.style.radius.xs;

        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(ring)
            .child(
                role_text(
                    div().min_w_0().overflow_hidden(),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(caption_color)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label.clone()),
            )
            .child(
                role_text(div().flex_shrink_0(), TypographyRole::Metadata, size, cx)
                    .text_color(metadata_color)
                    .child(count),
            );

        let mut tracks = h_flex().w_full().min_w_0().gap(ring);
        for (index, segment) in segments.iter().enumerate() {
            let sample = motion::spring(
                ElementId::NamedChild(Arc::new(self.id.clone()), format!("segment-{index}").into()),
                segment.fill,
                MotionSpring::Move,
                window,
                cx,
            )
            .clamp(0., 1.);
            tracks = tracks.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(bar)
                    .rounded(radius)
                    .bg(track_color)
                    .overflow_hidden()
                    .child(div().h_full().w(relative(sample)).bg(if segment.failed {
                        danger
                    } else {
                        accent
                    })),
            );
        }
        let tracks = tracks
            .id(ElementId::NamedChild(
                Arc::new(self.id.clone()),
                "track".into(),
            ))
            .role(Role::ProgressIndicator)
            .aria_label(label)
            .when_some(accessible, |tracks, value| {
                tracks
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(100.)
                    .aria_numeric_value(f64::from(value) * 100.)
            });

        v_flex()
            .w_full()
            .min_w_0()
            .gap(ring)
            .child(header)
            .child(tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::{StageSegment, stage_segments, whole_progress};

    #[test]
    fn computes_completed_current_pending_and_failed_segments() {
        let segments = stage_segments(4, 1, Some(0.5), None);
        assert_eq!(
            segments,
            vec![
                StageSegment {
                    fill: 1.,
                    failed: false
                },
                StageSegment {
                    fill: 0.5,
                    failed: false
                },
                StageSegment {
                    fill: 0.,
                    failed: false
                },
                StageSegment {
                    fill: 0.,
                    failed: false
                },
            ]
        );

        let failed = stage_segments(4, 1, Some(0.9), Some(2));
        assert_eq!(
            failed,
            vec![
                StageSegment {
                    fill: 1.,
                    failed: false
                },
                StageSegment {
                    fill: 1.,
                    failed: false
                },
                StageSegment {
                    fill: 1.,
                    failed: true
                },
                StageSegment {
                    fill: 0.,
                    failed: false
                },
            ]
        );
    }

    #[test]
    fn segment_fractions_handle_empty_nonfinite_and_completion() {
        assert!(stage_segments(0, 0, None, None).is_empty());

        let nonfinite = stage_segments(3, 1, Some(f32::NAN), None);
        assert_eq!(nonfinite[1].fill, 0.);

        let infinite = stage_segments(3, 1, Some(f32::INFINITY), None);
        assert_eq!(infinite[1].fill, 0.);

        let complete = stage_segments(3, 9, Some(0.4), None);
        assert!(complete.iter().all(|segment| segment.fill == 1.));
        assert_eq!(whole_progress(3, 9, Some(0.4), None), Some(1.));

        let out_of_range = stage_segments(3, 1, Some(0.5), Some(7));
        assert_eq!(out_of_range, stage_segments(3, 1, Some(0.5), None));
        assert_eq!(whole_progress(3, 1, Some(0.5), Some(7)), Some(0.5));
        assert_eq!(whole_progress(3, 1, None, None), None);
    }
}
