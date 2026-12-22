extern crate gpui_kit as gpui;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::playback::{
    FrameStep, PixelSize, PlaybackError, PlaybackSnapshot, PlaybackStatus, SeekMode, SessionId,
};
use gpui::base::ElementExt as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui::component::{Icon, Sizable as _, Size as ControlSize};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, ElementId, Entity, Font,
    FocusHandle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ObjectFit, ParentElement as _, Pixels, Render, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Task,
    TestSupportExt as _, TextRun, WeakEntity, Window, WindowVisibility, canvas, container_query,
    div, fill, font, img, point, px,
};
use rust_i18n::t;
use theme::{AppTheme, MediaBackdrop, ResolvedMode, TypographyRole};

use super::playback::{
    DisplayFrame, FRAME_SEEK, INACTIVITY, LOADING_DELAY, PlaybackAlert, PlaybackAlertTone,
    PlaybackKind, PlaybackRecovery, PlaybackRuntime, PlaybackSource, PlaybackState, SeekNote,
    SeekOutcome, autoplay_policy, clamp_duration, drop_display_frame, loop_default,
    persist_audio_preference, rate_label, rate_step, seek_target,
};
use crate::design::icons::{Concept, concept};
use crate::design::{
    FloatingToolbar, InlineAlert, StatusTone, action_button, action_button_sized, scaled,
    selected_control, typography,
};
use crate::format;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

pub(crate) const TRANSPORT_CONTROL_SIZE: ControlSize = ControlSize::Medium;
pub(crate) const TIMELINE_THUMB_RADIUS: f32 = 8.;
const TIMELINE_TRACK_WIDTH: f32 = 180.;
const TIMELINE_WIDTH: f32 = TIMELINE_TRACK_WIDTH + TIMELINE_THUMB_RADIUS * 2.;
const ALERT_WIDTH: f32 = 420.;
const PLACEHOLDER_ICON: f32 = 32.;

type Handler = dyn Fn(&mut Window, &mut App);

#[cfg(test)]
fn timeline_thumb_span(track_width: f32, fraction: f32) -> (f32, f32) {
    if !track_width.is_finite() || track_width <= 0. {
        return (0., 0.);
    }
    let radius = TIMELINE_THUMB_RADIUS.min(track_width / 2.);
    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    let center = radius + fraction * (track_width - radius * 2.);
    (center - radius, center + radius)
}

pub(crate) fn transport_timecode(position: Duration, duration: Option<Duration>) -> SharedString {
    match duration {
        Some(duration) => format!(
            "{} / {}",
            format::media_duration(position),
            format::media_duration(duration)
        )
        .into(),
        None => format::media_duration(position).into(),
    }
}

fn transport_text_width(
    text: &SharedString,
    role: TypographyRole,
    size: ControlSize,
    window: &Window,
    cx: &App,
) -> Pixels {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.typography(role, size);
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight: metrics.weight,
            ..font(metrics.family)
        },
        color: theme.colors.text.primary,
        ..Default::default()
    };
    window
        .text_system()
        .shape_line(text.clone(), scaled(metrics.size, cx), &[run], None)
        .width
}

fn transport_chrome_width(theme: &AppTheme) -> Pixels {
    theme.style.layout.floating_toolbar_padding_x * 2. + theme.style.border.width * 2.
}

fn transport_control_width(theme: &AppTheme, cx: &App) -> Pixels {
    scaled(
        theme.style.size_metrics(TRANSPORT_CONTROL_SIZE).button_height,
        cx,
    )
}

fn transport_rate_width(
    theme: &AppTheme,
    rate_text: &SharedString,
    window: &Window,
    cx: &App,
) -> Pixels {
    let metrics = theme.style.size_metrics(TRANSPORT_CONTROL_SIZE);
    transport_text_width(
        rate_text,
        TypographyRole::Button,
        TRANSPORT_CONTROL_SIZE,
        window,
        cx,
    ) + scaled(metrics.button_padding_x, cx) * 2.
}

fn wide_transport_width(
    theme: &AppTheme,
    control: Pixels,
    time_width: Pixels,
    rate_width: Pixels,
) -> Pixels {
    transport_chrome_width(theme)
        + control * 3.
        + rate_width
        + time_width
        + theme.style.space.control_gap * 3.
        + theme.style.space.section_gap * 2.
        + px(TIMELINE_WIDTH)
}

fn compact_transport_width_with_timecode(
    theme: &AppTheme,
    control: Pixels,
    time_width: Pixels,
    rate_width: Pixels,
) -> Pixels {
    transport_chrome_width(theme)
        + control * 3.
        + rate_width
        + time_width
        + theme.style.layout.floating_toolbar_gap * 5.
        + px(TIMELINE_THUMB_RADIUS * 2.)
        + control
}

struct Scrub {
    restore: PlaybackSnapshot,
    target: Duration,
    watch: Option<u64>,
}

pub struct VideoPlayer {
    id: ElementId,
    runtime: Entity<PlaybackRuntime>,
    session: Option<SessionId>,
    source: PlaybackSource,
    snapshot: PlaybackSnapshot,
    frame: Option<DisplayFrame>,
    frame_serial: u64,
    display_pull_armed: bool,
    poster: Option<Arc<RenderImage>>,
    slider: Entity<SliderState>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    autoplay_enabled: bool,
    play_on_ready: bool,
    autoplay_done: bool,
    loop_override: Option<bool>,
    markers: Vec<Duration>,
    return_applied: bool,
    on_return: Option<Rc<Handler>>,
    on_retry: Option<Rc<Handler>>,
    on_open_external: Option<Rc<Handler>>,
    on_reveal: Option<Rc<Handler>>,
    backdrop: Option<MediaBackdrop>,
    controls_visible: bool,
    controls_generation: u64,
    controls_task: Option<Task<()>>,
    loading_task: Option<Task<()>>,
    loading_generation: u64,
    show_spinner: bool,
    hovered_controls: bool,
    has_focus: bool,
    active: bool,
    scrub: Option<Scrub>,
    command_error: Option<PlaybackError>,
    _subscriptions: Vec<Subscription>,
}

impl VideoPlayer {
    pub fn new(
        id: impl Into<ElementId>,
        source: PlaybackSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime = PlaybackState::ensure(cx);
        let focus = cx.focus_handle();
        let window_handle = window.window_handle();
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(1.)
                .step(0.001)
                .default_value(0.)
        });
        let mut subscriptions = Vec::new();
        let observed = runtime.clone();
        subscriptions.push(cx.observe(&observed, |this, runtime, cx| {
            this.sync(&runtime, cx);
        }));
        subscriptions.push(cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
            this.on_slider(event, cx);
        }));
        subscriptions.push(cx.on_focus_in(&focus, window, |this, _, cx| {
            this.has_focus = true;
            this.reveal_controls(cx);
        }));
        subscriptions.push(cx.on_blur(&focus, window, |this, window, cx| {
            this.has_focus = this.focus.contains_focused(window, cx);
            this.arm_controls_timer(cx);
        }));
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            this.active = window.is_window_active();
            this.arm_controls_timer(cx);
        }));
        subscriptions.push(
            cx.observe_window_visibility(window, |this, visibility, _, cx| {
                this.on_visibility(visibility, cx);
            }),
        );
        subscriptions.push(cx.on_release(|player, cx| {
            player.cancel_tasks();
            drop_display_frame(player.frame.take(), cx);
            if let Some(session) = player.session.take()
                && let Err(error) = player
                    .runtime
                    .downgrade()
                    .update(cx, |runtime, cx| runtime.close(session, cx))
            {
                logging::debug!(reason = %error, "playback player released after runtime");
            }
        }));
        let active = window.is_window_active();
        let mut player = Self {
            id: id.into(),
            runtime,
            session: None,
            source,
            snapshot: PlaybackSnapshot::default(),
            frame: None,
            frame_serial: 0,
            display_pull_armed: false,
            poster: None,
            slider,
            focus,
            window: window_handle,
            autoplay_enabled: true,
            play_on_ready: false,
            autoplay_done: false,
            loop_override: None,
            markers: Vec::new(),
            return_applied: false,
            on_return: None,
            on_retry: None,
            on_open_external: None,
            on_reveal: None,
            backdrop: None,
            controls_visible: true,
            controls_generation: 0,
            controls_task: None,
            loading_task: None,
            loading_generation: 0,
            show_spinner: false,
            hovered_controls: false,
            has_focus: false,
            active,
            scrub: None,
            command_error: None,
            _subscriptions: subscriptions,
        };
        player.open_source(player.source.clone(), cx);
        player
    }

    pub fn autoplay_muted(mut self, enabled: bool) -> Self {
        self.autoplay_enabled = enabled;
        self
    }

    pub fn play_on_ready(mut self) -> Self {
        self.play_on_ready = true;
        self
    }

    pub fn toggle_transport(&mut self, cx: &mut Context<Self>) {
        self.toggle_play(cx);
    }

    pub fn seek(&mut self, position: Duration, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let target = clamp_duration(position, duration);
        self.runtime.update(cx, |runtime, cx| {
            runtime.seek(session, target, SeekMode::Accurate, cx)
        });
        self.reveal_controls(cx);
        cx.notify();
    }

    pub fn loop_(mut self, looping: bool) -> Self {
        self.loop_override = Some(looping);
        self
    }

    pub fn markers(mut self, markers: Vec<Duration>) -> Self {
        self.markers = markers;
        self
    }

    #[cfg(feature = "playground")]
    pub(crate) fn set_markers(&mut self, markers: Vec<Duration>, cx: &mut Context<Self>) {
        if self.markers != markers {
            self.markers = markers;
            cx.notify();
        }
    }

    pub fn poster(mut self, poster: Arc<RenderImage>) -> Self {
        self.poster = Some(poster);
        self
    }

    pub fn backdrop(mut self, backdrop: MediaBackdrop) -> Self {
        self.backdrop = Some(backdrop);
        self
    }

    pub(super) fn set_backdrop(&mut self, backdrop: MediaBackdrop, cx: &mut Context<Self>) {
        self.backdrop = Some(backdrop);
        cx.notify();
    }

    pub fn set_display_size(&mut self, size: Option<PixelSize>, cx: &mut Context<Self>) {
        self.source.set_display_size(size);
        if let Some(session) = self.session {
            self.runtime
                .update(cx, |runtime, cx| runtime.set_video_size(session, size, cx));
        }
    }

    pub fn on_return(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_return = Some(Rc::new(handler));
        self.return_applied = false;
        self
    }

    pub fn on_retry(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_retry = Some(Rc::new(handler));
        self
    }

    pub fn on_open_external(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open_external = Some(Rc::new(handler));
        self
    }

    pub fn on_reveal(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reveal = Some(Rc::new(handler));
        self
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn session(&self) -> Option<SessionId> {
        self.session
    }

    pub fn snapshot(&self) -> &PlaybackSnapshot {
        &self.snapshot
    }

    pub fn controls_visible(&self) -> bool {
        self.controls_visible
    }

    pub fn is_scrubbing(&self) -> bool {
        self.scrub.is_some()
    }

    pub fn command_error(&self) -> Option<&PlaybackError> {
        self.command_error.as_ref()
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel_tasks();
        if let Some(session) = self.session.take() {
            self.runtime
                .update(cx, |runtime, cx| runtime.close(session, cx));
        }
        let frame = self.frame.take();
        drop_display_frame(frame, cx);
        self.snapshot = PlaybackSnapshot::default();
        self.command_error = None;
        cx.notify();
    }

    fn cancel_tasks(&mut self) {
        self.controls_task = None;
        self.loading_task = None;
        self.show_spinner = false;
    }

    fn open_source(&mut self, source: PlaybackSource, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            self.runtime
                .update(cx, |runtime, cx| runtime.close(session, cx));
        }
        let frame = self.frame.take();
        drop_display_frame(frame, cx);
        self.frame_serial = 0;
        self.autoplay_done = false;
        if self.source.path() != source.path() {
            self.loop_override = None;
        }
        self.return_applied = false;
        self.command_error = None;
        self.scrub = None;
        self.snapshot = PlaybackSnapshot::default();
        self.snapshot.status = PlaybackStatus::Loading;
        let muted = self.runtime.read(cx).preferred_muted();
        let video_size = source.display_size_ref();
        let opened = source.clone();
        let session = self.runtime.update(cx, |runtime, cx| {
            runtime.open(opened, PlaybackKind::Video, muted, false, video_size, cx)
        });
        self.source = source;
        self.session = Some(session);
        self.show_spinner = false;
        self.begin_loading_timer(cx);
        self.reveal_controls(cx);
        self.set_slider(0., cx);
        cx.notify();
    }

    fn begin_loading_timer(&mut self, cx: &mut Context<Self>) {
        self.loading_generation = self.loading_generation.saturating_add(1);
        let generation = self.loading_generation;
        self.loading_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_DELAY).await;
            if let Err(error) = this.update(cx, |player, cx| {
                player.loading_timeout(generation, cx);
            }) {
                logging::debug!(reason = %error, "playback loading timer dropped");
            }
        }));
    }

    fn loading_timeout(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.loading_generation {
            return;
        }
        if self.snapshot.status == PlaybackStatus::Loading && self.frame.is_none() {
            self.show_spinner = true;
            cx.notify();
        }
    }

    fn sync(&mut self, runtime: &Entity<PlaybackRuntime>, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let info = {
            let runtime = runtime.read(cx);
            runtime.session(session).map(|entry| {
                let frame_serial = entry.frame_serial();
                let frame = (frame_serial != self.frame_serial)
                    .then(|| entry.frame().cloned())
                    .flatten();
                (
                    entry.snapshot().clone(),
                    frame_serial,
                    frame,
                    entry.seek_note().cloned(),
                    entry.command_error().cloned(),
                )
            })
        };
        let Some((snapshot, frame_serial, frame, seek, command_error)) = info else {
            self.session = None;
            let frame = self.frame.take();
            drop_display_frame(frame, cx);
            self.snapshot = PlaybackSnapshot::default();
            self.command_error = None;
            cx.notify();
            return;
        };
        let was_playing = self.snapshot.status == PlaybackStatus::Playing;
        self.snapshot = snapshot;
        self.command_error = command_error;
        if self.snapshot.status == PlaybackStatus::Idle && self.frame.is_some() {
            let frame = self.frame.take();
            drop_display_frame(frame, cx);
            self.frame_serial = 0;
        }
        if self.scrub.is_some() && self.command_error.is_some() {
            self.cancel_scrub(cx);
        }
        if let Some(frame) = frame {
            let previous = self.frame.replace(frame);
            drop_display_frame(previous, cx);
            self.frame_serial = frame_serial;
            self.show_spinner = false;
            self.loading_task = None;
        }
        self.sync_slider(cx);
        self.apply_ready_policy(cx);
        self.apply_return_action(cx);
        self.handle_seek_note(seek, cx);
        if self.current_alert().is_some() {
            self.reveal_controls(cx);
        }
        if self.snapshot.status == PlaybackStatus::Playing && !was_playing {
            self.reveal_controls(cx);
        }
        self.arm_controls_timer(cx);
        if self.snapshot.status == PlaybackStatus::Playing
            && runtime.read(cx).pulls_display_frames()
        {
            self.arm_display_pull_from_window(cx);
        }
        cx.notify();
    }

    fn arm_display_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.display_pull_armed {
            return;
        }
        self.display_pull_armed = true;
        Self::schedule_display_pull(cx.entity().downgrade(), window);
    }

    fn arm_display_pull_from_window(&mut self, cx: &mut Context<Self>) {
        if self.display_pull_armed {
            return;
        }
        let player = cx.entity().downgrade();
        let armed = self
            .window
            .update(cx, move |_, window, _| Self::schedule_display_pull(player, window));
        match armed {
            Ok(()) => self.display_pull_armed = true,
            Err(error) => {
                logging::debug!(reason = %error, "playback display frame callback not armed");
            }
        }
    }

    fn schedule_display_pull(player: WeakEntity<Self>, window: &mut Window) {
        window.on_next_frame(move |window, cx| {
            if let Err(error) = player.update(cx, |player, cx| {
                player.on_display_frame(window, cx);
            }) {
                logging::debug!(reason = %error, "playback display frame callback dropped");
            }
        });
    }

    fn on_display_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.display_pull_armed = false;
        let Some(session) = self.session else {
            return;
        };
        if self.snapshot.status != PlaybackStatus::Playing {
            return;
        }
        let pulled = self
            .runtime
            .update(cx, |runtime, _| runtime.pull_display_frame(session));
        if let Some((serial, frame)) = pulled {
            let previous = self.frame.replace(frame);
            drop_display_frame(previous, cx);
            self.frame_serial = serial;
            self.show_spinner = false;
            self.loading_task = None;
            cx.notify();
        }
        if self.session.is_some() && self.snapshot.status == PlaybackStatus::Playing {
            self.arm_display_pull(window, cx);
        }
    }

    fn sync_slider(&mut self, cx: &mut Context<Self>) {
        if self.scrub.is_some() {
            return;
        }
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let fraction = duration
            .filter(|duration| !duration.is_zero())
            .map(|duration| {
                self.snapshot.position.as_secs_f64() as f32 / duration.as_secs_f64() as f32
            })
            .unwrap_or_default();
        self.set_slider(fraction, cx);
    }

    fn set_slider(&mut self, fraction: f32, cx: &mut Context<Self>) {
        let fraction = fraction.clamp(0., 1.);
        let current = self.slider.read(cx).value().end();
        if (current - fraction).abs() <= 0.0005 {
            return;
        }
        let slider = self.slider.clone();
        if let Err(error) = self.window.update(cx, |_, window, cx| {
            slider.update(cx, |state, cx| state.set_value(fraction, window, cx));
        }) {
            logging::debug!(reason = %error, "playback slider window unavailable");
        }
    }

    fn apply_ready_policy(&mut self, cx: &mut Context<Self>) {
        if self.autoplay_done || self.snapshot.status != PlaybackStatus::Ready {
            return;
        }
        let Some(session) = self.session else {
            return;
        };
        self.autoplay_done = true;
        self.loading_task = None;
        self.show_spinner = false;
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let policy = autoplay_policy(self.source.origin_ref(), duration, cx.reduce_motion());
        let forced = self.play_on_ready;
        self.play_on_ready = false;
        let looping = self
            .loop_override
            .unwrap_or_else(|| loop_default(self.source.origin_ref(), duration));
        self.runtime
            .update(cx, |runtime, cx| runtime.set_looping(session, looping, cx));
        if self.loop_override.is_none() {
            self.loop_override = Some(looping);
        }
        if forced || (self.autoplay_enabled && policy.autoplay) {
            self.runtime
                .update(cx, |runtime, cx| runtime.play(session, cx));
        }
    }

    fn apply_return_action(&mut self, cx: &mut Context<Self>) {
        if self.return_applied {
            return;
        }
        let (Some(session), Some(handler)) = (self.session, self.on_return.clone()) else {
            return;
        };
        self.runtime
            .update(cx, |runtime, cx| runtime.set_return(session, handler, cx));
        self.return_applied = true;
    }

    fn handle_seek_note(&mut self, note: Option<SeekNote>, cx: &mut Context<Self>) {
        let completed = match (self.scrub.as_ref(), note.as_ref()) {
            (Some(scrub), Some(note)) => scrub.watch == Some(note.revision),
            (Some(_), None) | (None, Some(_)) | (None, None) => false,
        };
        if !completed {
            return;
        }
        let Some(note) = note else {
            return;
        };
        let Some(scrub) = self.scrub.take() else {
            return;
        };
        match note.outcome {
            SeekOutcome::Seeked => self.restore_scrub(scrub, cx),
            SeekOutcome::Failed(error) => {
                logging::debug!(reason = ?error, "playback scrub seek failed");
                self.restore_cancelled_scrub(scrub, cx);
            }
        }
    }

    fn restore_scrub(&mut self, scrub: Scrub, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        self.runtime.update(cx, |runtime, cx| {
            runtime.set_muted(session, scrub.restore.muted, cx);
            if scrub.restore.status == PlaybackStatus::Playing {
                runtime.play(session, cx);
            }
        });
        self.reveal_controls(cx);
    }

    fn restore_cancelled_scrub(&mut self, scrub: Scrub, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        self.runtime.update(cx, |runtime, cx| {
            runtime.seek(session, scrub.restore.position, SeekMode::Accurate, cx);
            runtime.set_muted(session, scrub.restore.muted, cx);
            if scrub.restore.status == PlaybackStatus::Playing {
                runtime.play(session, cx);
            }
        });
    }

    fn on_slider(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        match event {
            SliderEvent::Change(value) => {
                let fraction = fraction_of(*value);
                let target = self.timeline_target(fraction);
                self.scrub_to(target, cx);
            }
            SliderEvent::Release(value) => {
                let fraction = fraction_of(*value);
                let target = self.timeline_target(fraction);
                self.finish_scrub(target, cx);
            }
        }
    }

    fn timeline_target(&self, fraction: f32) -> Duration {
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
            .unwrap_or_default();
        let nanos = duration.as_secs_f64() * f64::from(fraction.clamp(0., 1.)) * 1_000_000_000.;
        Duration::from_nanos(nanos.round().clamp(0., u64::MAX as f64) as u64)
    }

    pub(crate) fn scrub_to(&mut self, target: Duration, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let target = clamp_duration(target, duration);
        if self.scrub.is_none() {
            let restore = self.snapshot.clone();
            self.scrub = Some(Scrub {
                restore,
                target,
                watch: None,
            });
            self.runtime.update(cx, |runtime, cx| {
                runtime.set_muted(session, true, cx);
                if runtime
                    .session(session)
                    .is_some_and(|entry| entry.snapshot().status == PlaybackStatus::Playing)
                {
                    runtime.pause(session, cx);
                }
            });
        }
        if let Some(scrub) = self.scrub.as_mut() {
            scrub.target = target;
        }
        self.runtime.update(cx, |runtime, cx| {
            runtime.seek(session, target, SeekMode::Keyframe, cx)
        });
        self.controls_visible = true;
        cx.notify();
    }

    pub(crate) fn finish_scrub(&mut self, target: Duration, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let target = clamp_duration(target, duration);
        let Some(mut scrub) = self.scrub.take() else {
            return;
        };
        scrub.target = target;
        let revision = self.runtime.update(cx, |runtime, cx| {
            runtime.seek(session, target, SeekMode::Accurate, cx)
        });
        scrub.watch = revision;
        self.scrub = Some(scrub);
        self.reveal_controls(cx);
        cx.notify();
    }

    pub(crate) fn cancel_scrub(&mut self, cx: &mut Context<Self>) {
        let Some(scrub) = self.scrub.take() else {
            return;
        };
        self.restore_cancelled_scrub(scrub, cx);
        self.reveal_controls(cx);
    }

    fn on_visibility(&mut self, visibility: WindowVisibility, cx: &mut Context<Self>) {
        match visibility {
            WindowVisibility::Hidden => {
                if let Some(session) = self.session {
                    self.runtime.update(cx, |runtime, cx| {
                        if runtime
                            .session(session)
                            .is_some_and(|entry| entry.snapshot().status == PlaybackStatus::Playing)
                        {
                            runtime.pause(session, cx);
                        }
                    });
                }
                self.controls_task = None;
                self.controls_visible = true;
                cx.notify();
            }
            WindowVisibility::Visible => {
                self.controls_visible = true;
                self.arm_controls_timer(cx);
                cx.notify();
            }
        }
    }

    fn reveal_controls(&mut self, cx: &mut Context<Self>) {
        self.controls_generation = self.controls_generation.saturating_add(1);
        self.controls_task = None;
        let changed = !self.controls_visible;
        self.controls_visible = true;
        self.arm_controls_timer(cx);
        if changed {
            cx.notify();
        }
    }

    fn arm_controls_timer(&mut self, cx: &mut Context<Self>) {
        let runs = self.active
            && self.controls_visible
            && self.snapshot.status == PlaybackStatus::Playing
            && !self.has_focus
            && !self.hovered_controls
            && self.scrub.is_none()
            && self.current_alert().is_none();
        if !runs {
            self.controls_task = None;
            return;
        }
        if self.controls_task.is_some() {
            return;
        }
        let generation = self.controls_generation;
        self.controls_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INACTIVITY).await;
            if let Err(error) = this.update(cx, |player, cx| {
                player.controls_timeout(generation, cx);
            }) {
                logging::debug!(reason = %error, "playback controls timer dropped");
            }
        }));
    }

    fn controls_timeout(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.controls_generation {
            return;
        }
        self.controls_task = None;
        let warning = self.current_alert().is_some();
        let hide = controls_should_hide(
            self.active,
            self.snapshot.status == PlaybackStatus::Playing,
            self.controls_visible,
            self.has_focus,
            self.hovered_controls,
            self.scrub.is_some(),
            warning,
        );
        if !hide {
            return;
        }
        self.controls_visible = false;
        cx.notify();
    }

    fn set_controls_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered_controls == hovered {
            return;
        }
        self.hovered_controls = hovered;
        if hovered {
            self.reveal_controls(cx);
        } else {
            self.arm_controls_timer(cx);
        }
    }

    fn current_alert(&self) -> Option<PlaybackAlert> {
        self.snapshot
            .error
            .as_ref()
            .or(self.command_error.as_ref())
            .and_then(PlaybackAlert::for_error)
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        match self.snapshot.status {
            PlaybackStatus::Playing => {
                self.runtime
                    .update(cx, |runtime, cx| runtime.pause(session, cx));
                self.controls_visible = true;
                self.controls_task = None;
            }
            PlaybackStatus::Ready => {
                self.runtime
                    .update(cx, |runtime, cx| runtime.play(session, cx));
                self.reveal_controls(cx);
            }
            PlaybackStatus::Paused | PlaybackStatus::Ended => {
                self.runtime
                    .update(cx, |runtime, cx| runtime.play(session, cx));
                self.reveal_controls(cx);
            }
            PlaybackStatus::Idle => self.open_source(self.source.clone(), cx),
            PlaybackStatus::Loading | PlaybackStatus::Error => return,
        }
        cx.notify();
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let muted = !self.snapshot.muted;
        let volume = self.snapshot.volume;
        self.runtime.update(cx, |runtime, cx| {
            runtime.set_muted(session, muted, cx);
            runtime.remember_audio(muted, volume);
        });
        persist_audio_preference(muted, volume, cx);
        self.reveal_controls(cx);
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let looping = !self.snapshot.looping;
        self.loop_override = Some(looping);
        self.runtime
            .update(cx, |runtime, cx| runtime.set_looping(session, looping, cx));
        self.reveal_controls(cx);
    }

    fn cycle_rate(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let rate = rate_step(self.snapshot.rate);
        self.runtime
            .update(cx, |runtime, cx| runtime.set_rate(session, rate, cx));
        self.reveal_controls(cx);
    }

    fn seek_by(&mut self, forward: bool, cx: &mut Context<Self>) {
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let target = seek_target(self.snapshot.position, FRAME_SEEK, forward, duration);
        self.seek(target, cx);
    }

    fn step_frame(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let step = if next {
            FrameStep::Next
        } else {
            FrameStep::Previous
        };
        self.runtime
            .update(cx, |runtime, cx| runtime.step(session, step, cx));
        self.reveal_controls(cx);
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handler) = self.on_retry.clone() {
            handler(window, cx);
            return;
        }
        self.open_source(self.source.clone(), cx);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "space" && !modifiers.modified() {
            if self.focus.is_focused(window) {
                self.toggle_play(cx);
                cx.stop_propagation();
            }
            return;
        }
        if modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform {
            match key {
                "left" => {
                    self.seek_by(false, cx);
                    cx.stop_propagation();
                }
                "right" => {
                    self.seek_by(true, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
            return;
        }
        if modifiers.modified() {
            return;
        }
        match key {
            "," => {
                self.step_frame(false, cx);
                cx.stop_propagation();
            }
            "." => {
                self.step_frame(true, cx);
                cx.stop_propagation();
            }
            "m" => {
                self.toggle_mute(cx);
                cx.stop_propagation();
            }
            "l" => {
                self.toggle_loop(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn display_frame(&self, alert: Option<&PlaybackAlert>) -> Option<DisplayFrame> {
        if let Some(alert) = alert
            && !alert.preserve_poster
        {
            return None;
        }
        self.frame
            .clone()
            .or_else(|| self.poster.clone().map(DisplayFrame::Image))
    }

    fn render_media(&self, frame: Option<DisplayFrame>, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        match frame {
            Some(DisplayFrame::Image(image)) => img(image)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            #[cfg(target_os = "macos")]
            Some(DisplayFrame::Surface(source)) => gpui::surface(source)
                .object_fit(ObjectFit::Contain)
                .size_full()
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(concept(Concept::Video))
                        .with_size(ControlSize::Size(px(PLACEHOLDER_ICON)))
                        .text_color(theme.colors.text.muted),
                )
                .into_any_element(),
        }
    }

    fn render_alert(&self, alert: &PlaybackAlert, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let tone = match alert.tone {
            PlaybackAlertTone::Info => StatusTone::Info,
            PlaybackAlertTone::Warning => StatusTone::Warning,
        };
        let message_key = alert.message;
        let message = t!(message_key).into_owned();
        let banner =
            InlineAlert::new(child_id(&self.id, "alert"), SharedString::from(message)).tone(tone);
        let mut actions: Vec<AnyElement> = Vec::new();
        for action in alert.actions {
            match action {
                PlaybackRecovery::Retry => actions.push(
                    action_button(child_id(&self.id, "alert-retry"), true, cx)
                        .label(t!("media.player.retry").into_owned())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.retry(window, cx);
                        }))
                        .into_any_element(),
                ),
                PlaybackRecovery::OpenExternal => {
                    if let Some(handler) = self.on_open_external.clone() {
                        actions.push(
                            action_button(child_id(&self.id, "alert-external"), true, cx)
                                .label(t!("media.player.open_external").into_owned())
                                .on_click(move |_, window, cx| {
                                    handler(window, cx);
                                })
                                .into_any_element(),
                        );
                    }
                }
                PlaybackRecovery::Reveal => {
                    if let Some(handler) = self.on_reveal.clone() {
                        actions.push(
                            action_button(child_id(&self.id, "alert-reveal"), true, cx)
                                .label(t!("media.player.reveal").into_owned())
                                .on_click(move |_, window, cx| {
                                    handler(window, cx);
                                })
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(theme.style.space.control_gap)
            .child(banner)
            .when(!actions.is_empty(), |element| {
                element.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(theme.style.space.control_gap)
                        .children(actions),
                )
            })
            .into_any_element()
    }

    fn render_controls(
        &mut self,
        known_width: Option<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let playing = self.snapshot.status == PlaybackStatus::Playing;
        let duration = self
            .snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration);
        let position = self
            .scrub
            .as_ref()
            .map(|scrub| scrub.target)
            .unwrap_or(self.snapshot.position);
        let time = transport_timecode(position, duration);
        let rate_text: SharedString =
            t!("media.player.rate", rate = rate_label(self.snapshot.rate))
                .into_owned()
                .into();
        let play_id = child_id(&self.id, "play");
        let loop_id = child_id(&self.id, "loop");
        let mute_id = child_id(&self.id, "mute");
        let rate_id = child_id(&self.id, "rate");
        let bar_id = child_id(&self.id, "toolbar");
        let play_label: SharedString = if playing {
            t!("media.player.pause").into_owned().into()
        } else {
            t!("media.player.play").into_owned().into()
        };
        let play = action_button_sized(play_id, true, TRANSPORT_CONTROL_SIZE, cx)
            .ghost()
            .icon(if playing {
                concept(Concept::Pause)
            } else {
                concept(Concept::Run)
            })
            .tooltip(play_label.clone())
            .accessibility_label(play_label)
            .flex_shrink_0()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)));
        let control = transport_control_width(&theme, cx);
        let time_width = transport_text_width(
            &time,
            TypographyRole::Metadata,
            theme.style.default_size,
            window,
            cx,
        );
        let rate_width = transport_rate_width(&theme, &rate_text, window, cx);
        let wide_layout = known_width.is_none_or(|width| {
            width >= wide_transport_width(&theme, control, time_width, rate_width)
        });
        let show_time = wide_layout
            || known_width.is_some_and(|width| {
                width
                    >= compact_transport_width_with_timecode(
                        &theme,
                        control,
                        time_width,
                        rate_width,
                    )
            });
        let group_gap = if wide_layout {
            theme.style.space.control_gap
        } else {
            theme.style.layout.floating_toolbar_gap
        };
        let timeline_label: SharedString = if show_time {
            t!("media.player.timeline").into_owned().into()
        } else {
            format!("{} {}", t!("media.player.timeline"), time.as_ref()).into()
        };
        let marker_positions = duration
            .map(|duration| marker_fractions(duration, &self.markers))
            .unwrap_or_default();
        let marker_ticks = (!marker_positions.is_empty())
            .then(|| render_marker_ticks(marker_positions, theme.border_strong()));
        let slider = Slider::new(&self.slider)
            .accessibility_label(timeline_label)
            .w_full()
            .flex_shrink_0();
        let slider_area = div()
            .relative()
            .w_full()
            .min_w_0()
            .child(slider)
            .when_some(marker_ticks, |area, ticks| area.child(ticks));
        let compact_row_width = known_width
            .map(|width| (width - transport_chrome_width(&theme)).max(px(0.)))
            .unwrap_or(px(0.));
        let track = if wide_layout {
            div()
                .flex_shrink_0()
                .w(px(TIMELINE_WIDTH))
                .px(px(TIMELINE_THUMB_RADIUS))
                .child(slider_area)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .px(px(TIMELINE_THUMB_RADIUS))
                .child(slider_area)
        };
        let track = track.id(child_id(&self.id, "timeline")).test_support();
        let looping = self.snapshot.looping;
        let loop_label: SharedString = t!("media.player.loop").into_owned().into();
        let loop_button = selected_control(
            action_button_sized(loop_id, true, TRANSPORT_CONTROL_SIZE, cx)
                .ghost()
                .icon(concept(Concept::Repeat))
                .tooltip(loop_label.clone())
                .accessibility_label(loop_label)
                .flex_shrink_0()
                .toggled(looping)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_loop(cx))),
            looping,
            cx,
        );
        let muted = self.snapshot.muted;
        let mute_label: SharedString = if muted {
            t!("media.player.unmute").into_owned().into()
        } else {
            t!("media.player.mute").into_owned().into()
        };
        let mute_button = action_button_sized(mute_id, true, TRANSPORT_CONTROL_SIZE, cx)
            .ghost()
            .icon(if muted {
                concept(Concept::VolumeMuted)
            } else {
                concept(Concept::VolumeOn)
            })
            .tooltip(mute_label.clone())
            .accessibility_label(mute_label)
            .flex_shrink_0()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx)));
        let rate_button = action_button(rate_id, true, cx)
            .with_size(TRANSPORT_CONTROL_SIZE)
            .flex_shrink_0()
            .ghost()
            .label(rate_text)
            .tooltip(t!("media.player.speed").into_owned())
            .on_click(cx.listener(|this, _, _, cx| this.cycle_rate(cx)));
        let time_label = typography(
            div()
                .id(child_id(&self.id, "time"))
                .test_support(),
            TypographyRole::Metadata,
            size,
            cx,
        )
        .text_color(theme.colors.text.secondary)
        .whitespace_nowrap()
        .flex_shrink_0()
        .child(time);
        let leading = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(group_gap)
            .child(play)
            .when(show_time, |leading| leading.child(time_label));
        let trailing = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(group_gap)
            .child(loop_button)
            .child(mute_button)
            .child(rate_button);
        let controls = if wide_layout {
            div()
                .flex()
                .items_center()
                .gap(theme.style.space.section_gap)
                .child(leading)
                .child(track)
                .child(trailing)
        } else {
            div()
                .w(compact_row_width)
                .min_w_0()
                .flex()
                .items_center()
                .gap(theme.style.layout.floating_toolbar_gap)
                .child(leading)
                .child(track)
                .child(trailing)
        };
        FloatingToolbar::new(bar_id).child(controls).into_any_element()
    }
}

impl Render for VideoPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let controls_width = window.use_keyed_state(
            (self.id.clone(), "controls-width"),
            cx,
            |_, _| Cell::new(None::<Pixels>),
        );
        let known_controls_width = controls_width.read(cx).get();
        let width_probe = {
            let state = controls_width.clone();
            container_query(move |size, window, cx| {
                if state.read(cx).get() != Some(size.width) {
                    let width = size.width;
                    window.defer(cx, move |_, cx| {
                        state.update(cx, |state, cx| {
                            if state.get() != Some(width) {
                                state.set(Some(width));
                                cx.notify();
                            }
                        });
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
        };
        let alert = self.current_alert();
        let frame = self.display_frame(alert.as_ref());
        let media = self.render_media(frame, cx);
        let player = cx.weak_entity();
        let display_size = self.source.display_size_ref();
        let status = self.snapshot.status;
        let playing = status == PlaybackStatus::Playing;
        let spinner =
            self.show_spinner && status == PlaybackStatus::Loading && self.frame.is_none();
        let controls_shown = self.controls_visible || !playing;
        let controls = self.render_controls(known_controls_width, window, cx);
        let backdrop = self.backdrop.unwrap_or(match theme.mode {
            ResolvedMode::Light => MediaBackdrop::Light,
            ResolvedMode::Dark => MediaBackdrop::Dark,
        });
        let reduce_motion = cx.reduce_motion();
        let opacity = motion::transition(
            child_id(&self.id, "controls-opacity"),
            if controls_shown { 1. } else { 0. },
            if reduce_motion || !self.active {
                MotionDuration::Instant
            } else if controls_shown {
                MotionDuration::Fast
            } else {
                MotionDuration::Normal
            },
            if controls_shown {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
            MotionChannel::Opacity,
            window,
            cx,
        );
        let alert_element = alert.as_ref().map(|alert| self.render_alert(alert, cx));
        let rate_unavailable = self.command_error == Some(PlaybackError::RateUnavailable);
        let rate_notice: SharedString = t!("media.player.rate_unavailable").into_owned().into();
        div()
            .id(self.id.clone())
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.media_backdrop(backdrop))
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.on_key_down(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.reveal_controls(cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                this.reveal_controls(cx);
            }))
            .child(width_probe)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_prepaint(move |bounds, window, cx| {
                        let scale = window.scale_factor();
                        let width = (bounds.size.width.as_f32() * scale).floor().max(1.);
                        let height = (bounds.size.height.as_f32() * scale).floor().max(1.);
                        let (Ok(width), Ok(height)) =
                            (u32::try_from(width as u64), u32::try_from(height as u64))
                        else {
                            return;
                        };
                        let size = Some(PixelSize(width, height));
                        if display_size != size {
                            window.defer(cx, move |_, cx| {
                                if let Some(player) = player.upgrade() {
                                    player
                                        .update(cx, |player, cx| player.set_display_size(size, cx));
                                }
                            });
                        }
                    })
                    .child(media)
                    .when(spinner, |element| {
                        element.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    gpui::component::spinner::Spinner::new()
                                        .with_size(ControlSize::Size(px(16.))),
                                ),
                        )
                    })
                    .when_some(alert_element, |element, alert| {
                        element.child(
                            div()
                                .absolute()
                                .bottom(theme.style.space.control_gap)
                                .left(px(0.))
                                .right(px(0.))
                                .flex()
                                .justify_center()
                                .px(theme.style.space.panel_padding)
                                .child(div().w_full().max_w(px(ALERT_WIDTH)).child(alert)),
                        )
                    })
                    .when(rate_unavailable, |element| {
                        element.child(
                            div()
                                .absolute()
                                .bottom(theme.style.space.control_gap)
                                .left(px(0.))
                                .right(px(0.))
                                .flex()
                                .justify_center()
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        theme.style.default_size,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.secondary)
                                    .child(rate_notice),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .id(child_id(&self.id, "controls"))
                    .flex_shrink_0()
                    .pt(theme.style.space.control_gap)
                    .pb(theme.style.space.panel_padding)
                    .flex()
                    .justify_center()
                    .opacity(opacity)
                    .on_hover(cx.listener(|this, hovered, _, cx| {
                        this.set_controls_hovered(*hovered, cx);
                    }))
                    .child(controls),
            )
    }
}

pub(crate) fn controls_should_hide(
    active: bool,
    playing: bool,
    visible: bool,
    focused: bool,
    hovered: bool,
    scrubbing: bool,
    warning: bool,
) -> bool {
    active && playing && visible && !focused && !hovered && !scrubbing && !warning
}

fn fraction_of(value: SliderValue) -> f32 {
    value.end().clamp(0., 1.)
}

fn marker_fractions(duration: Duration, markers: &[Duration]) -> Vec<f32> {
    let total = duration.as_secs_f64();
    if !total.is_finite() || total <= 0. {
        return Vec::new();
    }
    let mut fractions = markers
        .iter()
        .filter_map(|marker| {
            let fraction = marker.as_secs_f64() / total;
            (fraction.is_finite() && (0. ..=1.).contains(&fraction)).then_some(fraction as f32)
        })
        .collect::<Vec<_>>();
    fractions.sort_by(|left, right| left.total_cmp(right));
    fractions.dedup_by(|left, right| (*left - *right).abs() < 1e-4);
    fractions
}

fn render_marker_ticks(fractions: Vec<f32>, color: Hsla) -> AnyElement {
    canvas(
        move |_bounds, _window, _cx| {},
        move |bounds, _, window, _cx| {
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
                return;
            }
            let radius = TIMELINE_THUMB_RADIUS.min(width / 2.);
            let tick_width = px(2.).min(bounds.size.width);
            let tick_height = px(10.).min(bounds.size.height);
            let tick_y = bounds.origin.y + px((height - tick_height.as_f32()) / 2.);
            for fraction in fractions {
                let center = radius + fraction * (width - radius * 2.);
                let x = (center - tick_width.as_f32() / 2.)
                    .clamp(0., (width - tick_width.as_f32()).max(0.));
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.origin.x + px(x), tick_y),
                        gpui::Size {
                            width: tick_width,
                            height: tick_height,
                        },
                    ),
                    color,
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn child_id(base: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(base.clone()), SharedString::from(name))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use app::playback::{FakePlaybackBackend, PixelSize, PlaybackStatus};
    use gpui::component::slider::{SliderEvent, SliderValue};
    use gpui::test::TestWindowExt as _;
    use gpui::{
        Bounds, ElementId, Entity, Pixels, TestAppContext, VisualTestContext, px, size,
    };

    use super::super::audio::AudioPlayer;
    use super::super::playback::{PlaybackOrigin, test_support};
    use super::*;

    #[derive(Default)]
    struct PlaybackHost {
        videos: Vec<Entity<VideoPlayer>>,
        arrows: Rc<Cell<usize>>,
    }

    impl Render for PlaybackHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let arrows = self.arrows.clone();
            div()
                .size_full()
                .on_key_down(move |event, _, _| {
                    if event.keystroke.key == "right" && !event.keystroke.modifiers.modified() {
                        arrows.set(arrows.get() + 1);
                    }
                })
                .children(self.videos.iter().cloned())
        }
    }

    fn install(cx: &mut TestAppContext) -> (Entity<PlaybackRuntime>, Arc<FakePlaybackBackend>) {
        cx.update(|cx| {
            test_support::install_theme(cx);
            test_support::install(cx)
        })
    }

    fn open_window(cx: &mut TestAppContext) -> (&mut VisualTestContext, Entity<PlaybackHost>) {
        let (host, window) = cx.add_window_view(|_, _| PlaybackHost::default());
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        (window, host)
    }

    fn spawn_video(
        window: &mut VisualTestContext,
        host: &Entity<PlaybackHost>,
        source: PlaybackSource,
    ) -> Entity<VideoPlayer> {
        window.update(|window, cx| {
            let index = host.read(cx).videos.len();
            let player = cx.new(|cx| VideoPlayer::new(index, source, window, cx));
            host.update(cx, |host, cx| {
                host.videos.push(player.clone());
                cx.notify();
            });
            player
        })
    }

    fn spawn_audio(window: &mut VisualTestContext, source: PlaybackSource) -> Entity<AudioPlayer> {
        window
            .update(|window, cx| cx.new(|cx| AudioPlayer::new("audio-player", source, window, cx)))
    }

    fn ready_video(
        window: &mut VisualTestContext,
        player: &Entity<VideoPlayer>,
        fake: &FakePlaybackBackend,
        duration: Option<Duration>,
    ) -> SessionId {
        window.run_until_parked();
        let session = window
            .update(|_, cx| player.read(cx).session())
            .expect("video session");
        fake.complete_open(session, Ok(test_support::metadata(duration)));
        window.run_until_parked();
        session
    }

    fn snapshot(window: &mut VisualTestContext, player: &Entity<VideoPlayer>) -> PlaybackSnapshot {
        window.update(|_, cx| player.read(cx).snapshot().clone())
    }

    fn press(window: &mut VisualTestContext, key: &str) {
        window.update(|window, cx| window.press(key, cx));
        window.run_until_parked();
    }

    fn focus_player(window: &mut VisualTestContext, player: &Entity<VideoPlayer>) {
        window.update(|window, cx| {
            let focus = player.read(cx).focus_handle().clone();
            focus.focus(window, cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
    }

    fn blur_window(window: &mut VisualTestContext) {
        window.update(|window, cx| {
            window.blur(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
    }

    fn source(origin: PlaybackOrigin) -> PlaybackSource {
        PlaybackSource::new("/media/clip.webm")
            .origin(origin)
            .display_size(PixelSize(640, 360))
    }

    #[gpui_kit::test]
    fn video_autoplay_obeys_origin_duration_and_motion(cx: &mut TestAppContext) {
        let (_runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let viewer = source(PlaybackOrigin::Viewer);

        let short = spawn_video(window, &host, viewer.clone());
        ready_video(window, &short, &fake, Some(Duration::new(15, 0)));
        let state = snapshot(window, &short);
        assert_eq!(state.status, PlaybackStatus::Playing);
        assert!(state.muted);
        assert!(state.looping);

        focus_player(window, &short);
        press(window, "m");
        assert!(!snapshot(window, &short).muted);

        let unmuted = spawn_video(window, &host, viewer.clone());
        ready_video(window, &unmuted, &fake, Some(Duration::new(15, 0)));
        let state = snapshot(window, &unmuted);
        assert_eq!(state.status, PlaybackStatus::Playing);
        assert!(!state.muted);
        assert!(state.looping);

        let long = spawn_video(window, &host, viewer.clone());
        ready_video(
            window,
            &long,
            &fake,
            Some(Duration::new(15, 0) + Duration::from_millis(1)),
        );
        let state = snapshot(window, &long);
        assert_ne!(state.status, PlaybackStatus::Playing);
        assert!(!state.muted);
        assert!(!state.looping);

        let unknown = spawn_video(window, &host, viewer.clone());
        ready_video(window, &unknown, &fake, None);
        let state = snapshot(window, &unknown);
        assert_ne!(state.status, PlaybackStatus::Playing);
        assert!(!state.looping);

        window.update(|_, cx| cx.set_reduce_motion(true));
        let reduced = spawn_video(window, &host, viewer);
        ready_video(window, &reduced, &fake, Some(Duration::new(15, 0)));
        let state = snapshot(window, &reduced);
        assert_ne!(state.status, PlaybackStatus::Playing);
        assert!(!state.muted);
        window.update(|_, cx| cx.set_reduce_motion(false));

        for origin in [PlaybackOrigin::Card, PlaybackOrigin::Canvas] {
            let player = spawn_video(window, &host, source(origin));
            ready_video(window, &player, &fake, Some(Duration::new(15, 0)));
            let state = snapshot(window, &player);
            assert_ne!(state.status, PlaybackStatus::Playing);
            assert!(!state.muted);
            assert!(!state.looping);
        }

        let audio = spawn_audio(window, source(PlaybackOrigin::Audio));
        window.run_until_parked();
        let audio_session = window
            .update(|_, cx| audio.read(cx).session())
            .expect("audio session");
        fake.complete_open(
            audio_session,
            Ok(test_support::audio_metadata(Some(Duration::new(15, 0)))),
        );
        window.run_until_parked();
        let audio_state = window.update(|_, cx| audio.read(cx).snapshot().clone());
        assert_ne!(audio_state.status, PlaybackStatus::Playing);
        assert!(!audio_state.muted);
    }

    #[gpui_kit::test]
    fn dropping_video_and_audio_players_closes_their_sessions(cx: &mut TestAppContext) {
        let (runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        let video_session = ready_video(window, &player, &fake, Some(Duration::new(3, 0)));
        window.update(|_, cx| {
            host.update(cx, |host, cx| {
                host.videos.clear();
                cx.notify();
            });
        });
        window.update(|_, _| drop(player));
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(runtime.read(cx).session(video_session).is_none());
        });

        let audio = spawn_audio(window, source(PlaybackOrigin::Viewer));
        window.run_until_parked();
        let audio_session = window
            .update(|_, cx| audio.read(cx).session())
            .expect("audio session");
        window.update(|_, _| drop(audio));
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(runtime.read(cx).session(audio_session).is_none());
        });
    }

    #[gpui_kit::test]
    fn video_keys_seek_step_mute_and_loop_with_focus(cx: &mut TestAppContext) {
        let (_runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        ready_video(window, &player, &fake, Some(Duration::new(60, 0)));
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Ready);

        focus_player(window, &player);
        press(window, "space");
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Playing);

        press(window, "shift-right");
        assert_eq!(snapshot(window, &player).position, Duration::new(5, 0));
        press(window, "shift-left");
        assert_eq!(snapshot(window, &player).position, Duration::ZERO);

        press(window, ".");
        let state = snapshot(window, &player);
        assert_eq!(state.status, PlaybackStatus::Paused);
        assert!(state.position > Duration::ZERO);

        assert!(snapshot(window, &player).muted);
        press(window, "m");
        assert!(!snapshot(window, &player).muted);
        press(window, "m");
        assert!(snapshot(window, &player).muted);
        press(window, "m");
        assert!(!snapshot(window, &player).muted);
        press(window, "l");
        assert!(snapshot(window, &player).looping);

        let position = snapshot(window, &player).position;
        let forwarded = host.read_with(window, |host, _| host.arrows.get());
        press(window, "right");
        assert_eq!(
            host.read_with(window, |host, _| host.arrows.get()),
            forwarded + 1
        );
        assert_eq!(snapshot(window, &player).position, position);

        press(window, "space");
        let drag = SliderEvent::Change(SliderValue::Single(0.333));
        window.update(|_, cx| player.update(cx, |player, cx| player.on_slider(&drag, cx)));
        window.run_until_parked();
        assert!(window.update(|_, cx| player.read(cx).is_scrubbing()));
        let state = snapshot(window, &player);
        assert!(state.muted);
        assert_eq!(state.status, PlaybackStatus::Paused);

        let release = SliderEvent::Release(SliderValue::Single(0.5));
        window.update(|_, cx| player.update(cx, |player, cx| player.on_slider(&release, cx)));
        window.run_until_parked();
        assert!(!window.update(|_, cx| player.read(cx).is_scrubbing()));
        let state = snapshot(window, &player);
        assert_eq!(state.position, Duration::new(30, 0));
        assert_eq!(state.status, PlaybackStatus::Playing);
        assert!(!state.muted);

        let cancel_drag = SliderEvent::Change(SliderValue::Single(0.2));
        window.update(|_, cx| player.update(cx, |player, cx| player.on_slider(&cancel_drag, cx)));
        window.run_until_parked();
        window.update(|_, cx| player.update(cx, |player, cx| player.cancel_scrub(cx)));
        window.run_until_parked();
        assert!(!window.update(|_, cx| player.read(cx).is_scrubbing()));
        let state = snapshot(window, &player);
        assert_eq!(state.position, Duration::new(30, 0));
        assert_eq!(state.status, PlaybackStatus::Playing);

        let before = snapshot(window, &player).status;
        let mut activated = false;
        for _ in 0..32 {
            window.update(|window, cx| {
                window.focus_next(cx);
                window.render_frame(cx);
            });
            press(window, "space");
            if snapshot(window, &player).status != before {
                activated = true;
                break;
            }
        }
        assert!(activated);
    }

    #[gpui_kit::test]
    fn video_controls_hide_once_and_paused_frames_stop(cx: &mut TestAppContext) {
        let (runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        let session = ready_video(window, &player, &fake, Some(Duration::new(60, 0)));
        focus_player(window, &player);
        press(window, "space");
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Playing);

        window.update(|window, cx| window.blur(cx));
        window.update(|window, cx| window.render_frame(cx));
        window.cx.background_executor.advance_clock(INACTIVITY);
        window.run_until_parked();
        assert!(!window.update(|_, cx| player.read(cx).controls_visible()));

        focus_player(window, &player);
        window.update(|_, cx| player.update(cx, |player, cx| player.reveal_controls(cx)));
        window.cx.background_executor.advance_clock(INACTIVITY);
        window.run_until_parked();
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));

        blur_window(window);
        window
            .update(|_, cx| player.update(cx, |player, cx| player.set_controls_hovered(true, cx)));
        window.cx.background_executor.advance_clock(INACTIVITY);
        window.run_until_parked();
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));
        window
            .update(|_, cx| player.update(cx, |player, cx| player.set_controls_hovered(false, cx)));

        window.update(|_, cx| player.update(cx, |player, cx| player.toggle_play(cx)));
        window.run_until_parked();
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Paused);
        let notifications = window.update(|_, cx| runtime.read(cx).notifications());
        window.update(|_, cx| player.update(cx, |player, cx| player.reveal_controls(cx)));
        window
            .cx
            .background_executor
            .advance_clock(Duration::new(10, 0));
        window.run_until_parked();
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));
        assert_eq!(
            window.update(|_, cx| runtime.read(cx).notifications()),
            notifications
        );

        let serial = window.update(|_, cx| runtime.read(cx).frame_serial(session));
        fake.advance(Duration::new(2, 0));
        window.run_until_parked();
        assert_eq!(
            window.update(|_, cx| runtime.read(cx).frame_serial(session)),
            serial
        );

        let second = spawn_video(
            window,
            &host,
            PlaybackSource::new("/media/clip-two.webm").origin(PlaybackOrigin::Viewer),
        );
        window.run_until_parked();
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Idle);
        fake.complete_open(
            session,
            Ok(test_support::metadata(Some(Duration::new(60, 0)))),
        );
        window.run_until_parked();
        assert_eq!(snapshot(window, &player).status, PlaybackStatus::Idle);
        assert_eq!(snapshot(window, &second).status, PlaybackStatus::Loading);
        let second_session = window
            .update(|_, cx| second.read(cx).session())
            .expect("second session");
        fake.complete_open(
            second_session,
            Ok(test_support::metadata(Some(Duration::new(60, 0)))),
        );
        window.run_until_parked();
        assert_eq!(snapshot(window, &second).status, PlaybackStatus::Ready);

        let generation = window.update(|_, cx| player.read(cx).controls_generation);
        window.update(|_, cx| player.update(cx, |player, cx| player.reveal_controls(cx)));
        window.update(|_, cx| {
            player.update(cx, |player, cx| player.controls_timeout(generation - 1, cx))
        });
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));
        let current = window.update(|_, cx| player.read(cx).controls_generation);
        window.update(|_, cx| player.update(cx, |player, cx| player.controls_timeout(current, cx)));
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));

        assert!(controls_should_hide(
            true, true, true, false, false, false, false
        ));
        assert!(!controls_should_hide(
            false, true, true, false, false, false, false
        ));
        assert!(!controls_should_hide(
            true, false, true, false, false, false, false
        ));
        assert!(!controls_should_hide(
            true, true, false, false, false, false, false
        ));
        assert!(!controls_should_hide(
            true, true, true, true, false, false, false
        ));
        assert!(!controls_should_hide(
            true, true, true, false, true, false, false
        ));
        assert!(!controls_should_hide(
            true, true, true, false, false, true, false
        ));
        assert!(!controls_should_hide(
            true, true, true, false, false, false, true
        ));
    }

    #[gpui_kit::test]
    fn video_controls_hide_while_frames_keep_arriving(cx: &mut TestAppContext) {
        let (_runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        ready_video(window, &player, &fake, Some(Duration::new(60, 0)));
        window.update(|_, cx| {
            player.update(cx, |player, cx| player.toggle_play(cx));
        });
        window.run_until_parked();
        assert!(window.update(|_, cx| player.read(cx).controls_visible()));

        for _ in 0..5 {
            window
                .cx
                .background_executor
                .advance_clock(Duration::new(1, 0));
            fake.advance(Duration::from_millis(40));
            window.run_until_parked();
        }
        assert!(!window.update(|_, cx| player.read(cx).controls_visible()));
    }

    #[gpui_kit::test]
    fn playback_alerts_follow_media_states(cx: &mut TestAppContext) {
        let unsupported =
            PlaybackAlert::for_error(&PlaybackError::UnsupportedCodec).expect("unsupported");
        assert_eq!(unsupported.tone, PlaybackAlertTone::Info);
        assert!(unsupported.preserve_poster);
        assert!(!unsupported.retry);
        assert!(
            unsupported
                .actions
                .contains(&PlaybackRecovery::OpenExternal)
        );
        assert!(unsupported.actions.contains(&PlaybackRecovery::Reveal));

        let missing_plugin =
            PlaybackAlert::for_error(&PlaybackError::MissingPlugin).expect("missing plugin");
        assert_eq!(missing_plugin, unsupported);

        let missing = PlaybackAlert::for_error(&PlaybackError::FileMissing).expect("missing");
        assert_eq!(missing.tone, PlaybackAlertTone::Warning);
        assert!(!missing.preserve_poster);
        assert!(!missing.retry);
        assert!(missing.actions.contains(&PlaybackRecovery::Reveal));

        let changed = PlaybackAlert::for_error(&PlaybackError::FileChanged).expect("changed");
        assert!(changed.retry);
        assert!(!changed.preserve_poster);

        let device = PlaybackAlert::for_error(&PlaybackError::DeviceLost).expect("device");
        assert_eq!(device.tone, PlaybackAlertTone::Warning);
        assert!(device.preserve_poster);
        assert!(device.retry);
        assert!(device.actions.contains(&PlaybackRecovery::Retry));
        assert!(device.actions.contains(&PlaybackRecovery::OpenExternal));

        assert!(PlaybackAlert::for_error(&PlaybackError::RateUnavailable).is_none());
        assert!(PlaybackAlert::for_error(&PlaybackError::Busy).is_none());
        assert!(PlaybackAlert::for_error(&PlaybackError::Cancelled).is_none());
        assert!(PlaybackAlert::for_error(&PlaybackError::InvalidRequest).is_none());

        let english = t!("media.player.codec_unsupported", locale = "en").into_owned();
        let chinese = t!("media.player.codec_unsupported", locale = "zh-CN").into_owned();
        assert!(!english.is_empty());
        assert!(!chinese.is_empty());
        assert_ne!(english, chinese);
        let interrupted = t!("media.player.interrupted", locale = "zh-CN").into_owned();
        assert!(!interrupted.is_empty());

        let (_runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        let session = ready_video(window, &player, &fake, Some(Duration::new(60, 0)));
        fake.fail(session, PlaybackError::DeviceLost);
        window.run_until_parked();
        let alert = window
            .update(|_, cx| player.read(cx).current_alert())
            .expect("playback alert");
        assert_eq!(alert.tone, PlaybackAlertTone::Warning);
        assert!(alert.retry);

        let retried = Rc::new(Cell::new(false));
        let flag = retried.clone();
        window.update(|_, cx| {
            player.update(cx, |player, _cx| {
                player.on_retry = Some(Rc::new(move |_, _| flag.set(true)));
            });
        });
        window.update(|window, cx| {
            player.update(cx, |player, cx| player.retry(window, cx));
        });
        assert!(retried.get());
    }

    fn bounds_of(window: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
        window.update(|window, _| window.find(id).bounds())
    }

    fn video_at_width(
        cx: &mut TestAppContext,
        width: Pixels,
        font_size: Pixels,
    ) -> (
        &mut VisualTestContext,
        Entity<PlaybackHost>,
        Entity<VideoPlayer>,
        Arc<FakePlaybackBackend>,
    ) {
        let (_runtime, fake) = install(cx);
        cx.update(|cx| {
            gpui_kit::component::Theme::update(cx, |theme| theme.font_size = font_size);
        });
        let (window, host) = open_window(cx);
        window.update(|window, cx| {
            window.resize(size(width, px(240.)));
            window.bounds_changed(cx);
            window.activate_window();
        });
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        ready_video(window, &player, &fake, Some(Duration::from_secs(10)));
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        (window, host, player, fake)
    }

    #[gpui_kit::test]
    fn video_transport_fits_narrow_panel_with_scaled_type(cx: &mut TestAppContext) {
        let (window, _host, player, _fake) = video_at_width(cx, px(428.), px(17.5));
        let base = ElementId::from(0usize);
        let id = |name: &'static str| ElementId::from((base.clone(), name));
        let toolbar = bounds_of(window, id("toolbar"));
        let play = bounds_of(window, id("play"));
        let time = bounds_of(window, id("time"));
        let timeline = bounds_of(window, id("timeline"));
        let loop_button = bounds_of(window, id("loop"));
        let mute = bounds_of(window, id("mute"));
        let rate = bounds_of(window, id("rate"));
        let slider_id = player.read_with(window, |player, _| player.slider.entity_id());
        let slider = bounds_of(window, ("slider", slider_id));

        for (name, bounds) in [
            ("play", play),
            ("time", time),
            ("timeline", timeline),
            ("loop", loop_button),
            ("mute", mute),
            ("rate", rate),
        ] {
            assert!(
                bounds.left() >= toolbar.left() && bounds.right() <= toolbar.right(),
                "{name} stays inside the transport toolbar: {bounds:?} outside {toolbar:?}"
            );
            assert!(
                bounds.top() >= toolbar.top() && bounds.bottom() <= toolbar.bottom(),
                "{name} stays inside the transport toolbar height"
            );
        }
        assert!(
            toolbar.size.width <= px(428.) + px(0.5),
            "transport toolbar fits the narrow panel: {:?}",
            toolbar.size.width
        );
        assert!(play.right() <= time.left());
        assert!(time.right() <= timeline.left());
        assert!(timeline.right() <= loop_button.left());
        assert!(loop_button.right() <= mute.left());
        assert!(mute.right() <= rate.left());
        assert!(
            timeline.size.width > px(40.) && timeline.size.width < px(TIMELINE_WIDTH),
            "timeline shrinks to fit the narrow transport: {:?}",
            timeline.size.width
        );
        assert!(slider.size.width > px(20.));
        assert!(slider.left() >= timeline.left() && slider.right() <= timeline.right());
    }

    fn assert_compact_transport_fits(
        window: &mut VisualTestContext,
        player: &Entity<VideoPlayer>,
        width: Pixels,
        min_slider: Pixels,
        time_visible: Option<bool>,
    ) {
        let base = ElementId::from(0usize);
        let id = |name: &'static str| ElementId::from((base.clone(), name));
        let toolbar = bounds_of(window, id("toolbar"));
        let play = bounds_of(window, id("play"));
        let timeline = bounds_of(window, id("timeline"));
        let loop_button = bounds_of(window, id("loop"));
        let mute = bounds_of(window, id("mute"));
        let rate = bounds_of(window, id("rate"));
        let slider_id = player.read_with(window, |player, _| player.slider.entity_id());
        let slider = bounds_of(window, ("slider", slider_id));
        for (name, bounds) in [
            ("play", play),
            ("timeline", timeline),
            ("loop", loop_button),
            ("mute", mute),
            ("rate", rate),
        ] {
            assert!(
                bounds.left() >= toolbar.left() && bounds.right() <= toolbar.right(),
                "{name} stays inside the transport toolbar: {bounds:?} outside {toolbar:?}"
            );
            assert!(
                bounds.top() >= toolbar.top() && bounds.bottom() <= toolbar.bottom(),
                "{name} stays inside the transport toolbar height"
            );
        }
        assert!(toolbar.size.width <= width + px(0.5));
        assert!(play.right() <= timeline.left());
        assert!(timeline.right() <= loop_button.left());
        assert!(loop_button.right() <= mute.left());
        assert!(mute.right() <= rate.left());
        assert!(timeline.size.width > px(40.));
        assert!(slider.size.width >= min_slider);
        assert!(slider.left() >= timeline.left() && slider.right() <= timeline.right());
        if let Some(visible) = time_visible {
            let time_id = id("time");
            let time = window.update(move |window, _| {
                window
                    .try_find(time_id)
                    .map(|snapshot| snapshot.bounds())
            });
            assert_eq!(time.is_some(), visible);
            match time {
                Some(time) => {
                    assert!(time.left() >= toolbar.left() && time.right() <= toolbar.right());
                    assert!(play.right() <= time.left());
                    assert!(time.right() <= timeline.left());
                }
                None => assert!(play.right() <= timeline.left()),
            }
        }
    }

    #[gpui_kit::test]
    fn video_transport_fits_narrow_panel_at_default_type(cx: &mut TestAppContext) {
        let (window, _host, player, _fake) = video_at_width(cx, px(428.), px(14.));
        assert_compact_transport_fits(window, &player, px(428.), px(32.), Some(true));
    }

    #[gpui_kit::test]
    fn video_transport_keeps_timeline_usable_at_host_minimum(cx: &mut TestAppContext) {
        let (window, _host, player, _fake) = video_at_width(cx, px(287.), px(17.5));
        assert_compact_transport_fits(window, &player, px(287.), px(40.), Some(false));
    }

    #[gpui_kit::test]
    fn video_transport_keeps_timeline_usable_near_narrow_boundary(cx: &mut TestAppContext) {
        let (window, _host, player, _fake) = video_at_width(cx, px(303.), px(14.));
        assert_compact_transport_fits(window, &player, px(303.), px(32.), None);
    }

    #[gpui_kit::test]
    fn video_transport_keeps_wide_layout(cx: &mut TestAppContext) {
        let (window, _host, player, _fake) = video_at_width(cx, px(600.), px(14.));
        let base = ElementId::from(0usize);
        let id = |name: &'static str| ElementId::from((base.clone(), name));
        let toolbar = bounds_of(window, id("toolbar"));
        let timeline = bounds_of(window, id("timeline"));
        let slider_id = player.read_with(window, |player, _| player.slider.entity_id());
        let slider = bounds_of(window, ("slider", slider_id));
        assert_eq!(timeline.size.width, px(TIMELINE_WIDTH));
        assert_eq!(slider.size.width, px(TIMELINE_TRACK_WIDTH));
        assert!(toolbar.left() > px(0.));
        assert!(toolbar.right() < px(600.));
        assert!(timeline.left() < slider.left());
        assert!(slider.right() <= timeline.right());
    }

    #[test]
    fn timeline_thumb_stays_inside_its_reserved_padding() {
        let width = TIMELINE_TRACK_WIDTH;
        let (start, end) = timeline_thumb_span(width, 0.);
        assert!((start - 0.).abs() < 1e-4);
        assert!((end - TIMELINE_THUMB_RADIUS * 2.).abs() < 1e-4);
        let (start, end) = timeline_thumb_span(width, 1.);
        assert!((start - (width - TIMELINE_THUMB_RADIUS * 2.)).abs() < 1e-4);
        assert!((end - width).abs() < 1e-4);
        for fraction in [0., 0.25, 0.5, 0.75, 1.] {
            let (start, end) = timeline_thumb_span(width, fraction);
            assert!(start >= 0.);
            assert!(end <= width);
        }
        assert_eq!(timeline_thumb_span(f32::NAN, 0.5), (0., 0.));
        assert_eq!(timeline_thumb_span(0., 0.5), (0., 0.));
        assert_eq!(timeline_thumb_span(10., 0.5), (0., 10.));
    }

    #[test]
    fn marker_fractions_are_sorted_clamped_and_hidden_without_duration() {
        let duration = Duration::from_secs(10);
        let fractions = marker_fractions(
            duration,
            &[
                Duration::from_secs(8),
                Duration::from_secs(20),
                Duration::from_secs(2),
                Duration::from_secs(2),
            ],
        );
        assert_eq!(fractions, vec![0.2, 0.8]);
        assert!(marker_fractions(Duration::ZERO, &[Duration::from_secs(1)]).is_empty());
    }

    #[gpui_kit::test]
    fn video_seek_jumps_to_position_and_clamps_to_duration(cx: &mut TestAppContext) {
        let (_runtime, fake) = install(cx);
        let (window, host) = open_window(cx);
        let player = spawn_video(window, &host, source(PlaybackOrigin::Viewer));
        ready_video(window, &player, &fake, Some(Duration::new(10, 0)));
        window.update(|_, cx| {
            player.update(cx, |player, cx| player.seek(Duration::from_secs(4), cx));
        });
        window.run_until_parked();
        assert_eq!(snapshot(window, &player).position, Duration::from_secs(4));
        window.update(|_, cx| {
            player.update(cx, |player, cx| player.seek(Duration::from_secs(30), cx));
        });
        window.run_until_parked();
        assert_eq!(snapshot(window, &player).position, Duration::from_secs(10));
    }

    #[test]
    fn timecode_pairs_position_and_duration_without_wrapping() {
        let position = Duration::new(3, 0);
        let duration = Duration::new(10, 0);
        let time = transport_timecode(position, Some(duration));
        let (left, right) = time
            .split_once(" / ")
            .unwrap_or_else(|| (time.as_ref(), ""));
        assert_eq!(left, format::media_duration(position));
        assert_eq!(right, format::media_duration(duration));
        assert_eq!(
            transport_timecode(position, None).to_string(),
            format::media_duration(position)
        );
    }
}
