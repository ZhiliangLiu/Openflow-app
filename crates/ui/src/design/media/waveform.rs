extern crate gpui_kit as gpui;

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, RenderOnce, Styled as _, Window, canvas, div, fill, point, px,
};
use theme::AppTheme;

use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

const BAR_WIDTH: f32 = 2.;
const BAR_GAP: f32 = 1.;
const CARD_HEIGHT: f32 = 32.;
const VIEWER_HEIGHT: f32 = 64.;

type SeekHandler = dyn Fn(&f32, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct Waveform {
    id: ElementId,
    peaks: Arc<[f32]>,
    progress: f32,
    playhead: Option<bool>,
    enabled: bool,
    height: Pixels,
    on_seek: Option<Rc<SeekHandler>>,
}

impl Waveform {
    pub fn new(id: impl Into<ElementId>, peaks: Arc<[f32]>) -> Self {
        Self {
            id: id.into(),
            peaks,
            progress: 0.,
            playhead: None,
            enabled: true,
            height: px(CARD_HEIGHT),
            on_seek: None,
        }
    }

    pub fn progress(mut self, progress: f32) -> Self {
        self.progress = clamp_progress(progress);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub(crate) fn playhead(mut self, interpolate: bool) -> Self {
        self.playhead = Some(interpolate);
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = height;
        self
    }

    pub fn viewer_height(self) -> Self {
        self.height(px(VIEWER_HEIGHT))
    }

    pub fn on_seek(self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        let mut waveform = self;
        waveform.on_seek = Some(Rc::new(handler));
        waveform
    }
}

impl RenderOnce for Waveform {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = WaveformColors {
            accent: theme.colors.accent.default,
            muted: theme.colors.text.muted,
            border: theme.colors.border.default,
        };
        let peaks = self.peaks;
        let enabled = self.enabled;
        let playhead = self.playhead.is_some() && enabled;
        let progress = if playhead {
            motion::transition(
                (self.id.clone(), "playhead"),
                self.progress,
                if self.playhead == Some(true) && window.is_window_active() {
                    MotionDuration::Fast
                } else {
                    MotionDuration::Instant
                },
                MotionEasing::Linear,
                MotionChannel::Spatial,
                window,
                cx,
            )
        } else {
            self.progress
        };
        let measured: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let interactive = enabled && (playhead || !peaks.is_empty()) && self.on_seek.is_some();
        let handler = self.on_seek;
        let seek_bounds = measured.clone();
        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(self.height)
            .flex_shrink_0()
            .when(interactive, |element| {
                element.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let bounds = seek_bounds.get();
                    let Some(fraction) =
                        seek_fraction(event.position.x - bounds.origin.x, bounds.size.width)
                    else {
                        return;
                    };
                    if let Some(handler) = &handler {
                        handler(&fraction, window, cx);
                    }
                })
            })
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        measured.set(bounds);
                    },
                    move |bounds, _, window, _cx| {
                        paint_waveform(&peaks, progress, enabled, bounds, colors, window);
                        if playhead && bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                            let width = px(1.).min(bounds.size.width);
                            let offset =
                                (bounds.size.width * progress).min(bounds.size.width - width);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.origin.x + offset, bounds.origin.y),
                                    gpui::Size {
                                        width,
                                        height: bounds.size.height,
                                    },
                                ),
                                colors.accent,
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[derive(Clone, Copy)]
struct WaveformColors {
    accent: Hsla,
    muted: Hsla,
    border: Hsla,
}

fn paint_waveform(
    peaks: &[f32],
    progress: f32,
    enabled: bool,
    bounds: Bounds<Pixels>,
    colors: WaveformColors,
    window: &mut Window,
) {
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return;
    }
    let bars = bar_count(bounds.size.width);
    let bins = peaks.len() / 2;
    if bins == 0 || bars == 0 {
        window.paint_quad(fill(
            Bounds {
                origin: point(bounds.origin.x, bounds.origin.y + px(height / 2.)),
                size: gpui::Size {
                    width: bounds.size.width,
                    height: px(1.),
                },
            },
            colors.border,
        ));
        return;
    }
    let step = BAR_WIDTH + BAR_GAP;
    let half = height / 2.;
    let played_color = if enabled { colors.accent } else { colors.muted };
    for bar in 0..bars {
        let Some(range) = source_bin_range(bar, bars, bins) else {
            continue;
        };
        let amplitude = bar_amplitude(peaks, range);
        let bar_height = (amplitude * half).max(0.5);
        let center = bar as f32 * step + BAR_WIDTH / 2.;
        let played = progress * width >= center;
        let color = if played { played_color } else { colors.muted };
        let origin = point(
            bounds.origin.x + px(bar as f32 * step),
            bounds.origin.y + px(half - bar_height),
        );
        window.paint_quad(fill(
            Bounds {
                origin,
                size: gpui::Size {
                    width: px(BAR_WIDTH),
                    height: px(bar_height * 2.),
                },
            },
            color,
        ));
    }
}

pub(crate) fn bar_count(width: Pixels) -> usize {
    let width = width.as_f32();
    if !width.is_finite() || width <= 0. {
        return 0;
    }
    (width / (BAR_WIDTH + BAR_GAP)).floor() as usize
}

pub(crate) fn source_bin_range(bar: usize, bars: usize, bins: usize) -> Option<Range<usize>> {
    if bars == 0 || bins == 0 || bar >= bars {
        return None;
    }
    if bins >= bars {
        let start = (bar as u64 * bins as u64 / bars as u64) as usize;
        let end = ((bar as u64 + 1) * bins as u64 / bars as u64).max(start as u64 + 1) as usize;
        Some(start..end.min(bins))
    } else {
        let bin = (bar as u64 * bins as u64 / bars as u64) as usize;
        Some(bin..(bin + 1).min(bins))
    }
}

pub(crate) fn bar_amplitude(peaks: &[f32], range: Range<usize>) -> f32 {
    let mut amplitude: f32 = 0.;
    for bin in range {
        let low = peaks.get(bin * 2).copied().unwrap_or_default();
        let high = peaks.get(bin * 2 + 1).copied().unwrap_or_default();
        if low.is_finite() {
            amplitude = amplitude.max(low.abs());
        }
        if high.is_finite() {
            amplitude = amplitude.max(high.abs());
        }
    }
    amplitude.clamp(0., 1.)
}

pub(crate) fn clamp_progress(progress: f32) -> f32 {
    if progress.is_finite() {
        progress.clamp(0., 1.)
    } else {
        0.
    }
}

pub(crate) fn seek_fraction(offset: Pixels, width: Pixels) -> Option<f32> {
    let width = width.as_f32();
    if !width.is_finite() || width <= 0. {
        return None;
    }
    Some(clamp_progress(offset.as_f32() / width))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn peaks() -> Arc<[f32]> {
        Arc::from(vec![0., 1., -1., 0.5, 0., -0.25, 0.75, 0.])
    }

    #[test]
    fn contiguous_source_bin_mapping_covers_every_bin() {
        for (bars, bins) in [(4usize, 8usize), (8, 8), (16, 8), (3, 7), (1, 1), (7, 3)] {
            let mut next = 0;
            for bar in 0..bars {
                let range = source_bin_range(bar, bars, bins).expect("range");
                assert!(!range.is_empty(), "{bars} {bins} {bar}");
                if bins >= bars {
                    assert_eq!(range.start, next, "{bars} {bins} {bar}");
                    next = range.end;
                } else {
                    assert!(range.end <= bins);
                }
            }
            if bins >= bars {
                assert_eq!(next, bins);
            }
        }
        assert!(source_bin_range(0, 0, 4).is_none());
        assert!(source_bin_range(0, 4, 0).is_none());
        assert!(source_bin_range(4, 4, 8).is_none());
    }

    #[test]
    fn amplitude_and_progress_clamp_to_the_source() {
        let peaks = peaks();
        assert_eq!(bar_amplitude(&peaks, 0..1), 1.);
        assert_eq!(bar_amplitude(&peaks, 1..2), 1.);
        assert_eq!(bar_amplitude(&peaks, 2..3), 0.25);
        assert_eq!(bar_amplitude(&peaks, 3..4), 0.75);
        assert_eq!(bar_amplitude(&peaks, 4..4), 0.);
        assert_eq!(bar_amplitude(&[], 0..1), 0.);
        assert_eq!(clamp_progress(-1.), 0.);
        assert_eq!(clamp_progress(2.), 1.);
        assert_eq!(clamp_progress(f32::NAN), 0.);
        assert_eq!(seek_fraction(px(50.), px(100.)), Some(0.5));
        assert_eq!(seek_fraction(px(-10.), px(100.)), Some(0.));
        assert_eq!(seek_fraction(px(120.), px(100.)), Some(1.));
        assert!(seek_fraction(px(1.), px(0.)).is_none());
        assert_eq!(bar_count(px(0.)), 0);
        assert_eq!(bar_count(px(300.)), 100);
    }

    #[test]
    fn painter_reuses_the_shared_peaks_without_growing_them() {
        let peaks = peaks();
        let before = Arc::strong_count(&peaks);
        let bars = bar_count(px(1280.));
        let mut painted = 0;
        for bar in 0..bars {
            let Some(range) = source_bin_range(bar, bars, peaks.len() / 2) else {
                continue;
            };
            painted += 1;
            assert!(bar_amplitude(&peaks, range) <= 1.);
        }
        assert_eq!(painted, bars);
        assert_eq!(Arc::strong_count(&peaks), before);
    }
}
