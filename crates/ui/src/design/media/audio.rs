extern crate gpui_kit as gpui;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::playback::{PlaybackError, PlaybackSnapshot, PlaybackStatus, SeekMode, SessionId};
use gpui::base::motion::TransitionState;
use gpui::component::button::ButtonVariants as _;
use gpui::component::{Sizable as _, h_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::playback::{
    PlaybackAlert, PlaybackAlertTone, PlaybackKind, PlaybackRecovery, PlaybackRuntime,
    PlaybackSource, PlaybackState, persist_audio_preference, rate_label, rate_step, seek_target,
};
use super::video::{TRANSPORT_CONTROL_SIZE, transport_timecode};
use super::waveform::Waveform;
use crate::design::icons::{Concept, concept};
use crate::design::{
    FloatingToolbar, InlineAlert, StatusTone, action_button, action_button_sized, scaled,
    selected_control, typography,
};
use crate::motion::{MotionChannel, MotionDuration, MotionEasing, transition_policy};

type Handler = dyn Fn(&mut Window, &mut App);

pub struct AudioPlayer {
    id: ElementId,
    runtime: Entity<PlaybackRuntime>,
    session: Option<SessionId>,
    source: PlaybackSource,
    snapshot: PlaybackSnapshot,
    interpolate_playhead: bool,
    peaks: Arc<[f32]>,
    focus: FocusHandle,
    on_return: Option<Rc<Handler>>,
    on_retry: Option<Rc<Handler>>,
    on_open_external: Option<Rc<Handler>>,
    on_reveal: Option<Rc<Handler>>,
    return_applied: bool,
    play_on_ready: bool,
    command_error: Option<PlaybackError>,
    _subscriptions: Vec<Subscription>,
}

impl AudioPlayer {
    pub fn new(
        id: impl Into<ElementId>,
        source: PlaybackSource,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime = PlaybackState::ensure(cx);
        let focus = cx.focus_handle();
        let mut subscriptions = Vec::new();
        let observed = runtime.clone();
        subscriptions.push(cx.observe(&observed, |this, runtime, cx| {
            this.sync(&runtime, cx);
        }));
        subscriptions.push(cx.on_release(|player, cx| {
            if let Some(session) = player.session.take()
                && let Err(error) = player
                    .runtime
                    .downgrade()
                    .update(cx, |runtime, cx| runtime.close(session, cx))
            {
                logging::debug!(reason = %error, "playback player released after runtime");
            }
        }));
        let muted = runtime.read(cx).preferred_muted();
        let opened = source.clone();
        let session = runtime.update(cx, |runtime, cx| {
            runtime.open(opened, PlaybackKind::Audio, muted, false, None, cx)
        });
        Self {
            id: id.into(),
            runtime,
            session: Some(session),
            source,
            snapshot: PlaybackSnapshot::default(),
            interpolate_playhead: false,
            peaks: Arc::from(Vec::new()),
            focus,
            on_return: None,
            on_retry: None,
            on_open_external: None,
            on_reveal: None,
            return_applied: false,
            play_on_ready: false,
            command_error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn play_on_ready(mut self) -> Self {
        self.play_on_ready = true;
        self
    }

    pub fn toggle_transport(&mut self, cx: &mut Context<Self>) {
        self.toggle_play(cx);
    }

    pub fn peaks(mut self, peaks: Arc<[f32]>) -> Self {
        self.peaks = peaks;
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

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            self.runtime
                .update(cx, |runtime, cx| runtime.close(session, cx));
        }
        self.snapshot = PlaybackSnapshot::default();
        self.interpolate_playhead = false;
        self.command_error = None;
        cx.notify();
    }

    fn sync(&mut self, runtime: &Entity<PlaybackRuntime>, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let info = {
            let runtime = runtime.read(cx);
            runtime
                .session(session)
                .map(|entry| (entry.snapshot().clone(), entry.command_error().cloned()))
        };
        let Some((snapshot, command_error)) = info else {
            self.session = None;
            self.snapshot = PlaybackSnapshot::default();
            self.interpolate_playhead = false;
            self.command_error = None;
            cx.notify();
            return;
        };
        if snapshot.position != self.snapshot.position
            || snapshot.revision != self.snapshot.revision
            || snapshot.status != self.snapshot.status
        {
            self.interpolate_playhead = advances_playhead(&self.snapshot, &snapshot);
        }
        self.snapshot = snapshot;
        self.command_error = command_error;
        self.apply_return_action(cx);
        if self.play_on_ready && self.snapshot.status == PlaybackStatus::Ready {
            self.play_on_ready = false;
            self.runtime
                .update(cx, |runtime, cx| runtime.play(session, cx));
        }
        cx.notify();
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

    fn duration(&self) -> Option<Duration> {
        self.snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
    }

    fn progress(&self) -> f32 {
        self.duration()
            .filter(|duration| !duration.is_zero())
            .map(|duration| {
                self.snapshot.position.as_secs_f64() as f32 / duration.as_secs_f64() as f32
            })
            .unwrap_or_default()
            .clamp(0., 1.)
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        match self.snapshot.status {
            PlaybackStatus::Playing => self
                .runtime
                .update(cx, |runtime, cx| runtime.pause(session, cx)),
            PlaybackStatus::Ready | PlaybackStatus::Paused | PlaybackStatus::Ended => self
                .runtime
                .update(cx, |runtime, cx| runtime.play(session, cx)),
            PlaybackStatus::Idle => self.reopen(cx),
            PlaybackStatus::Loading | PlaybackStatus::Error => return,
        }
        cx.notify();
    }

    fn reopen(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            self.runtime
                .update(cx, |runtime, cx| runtime.close(session, cx));
        }
        let muted = self.runtime.read(cx).preferred_muted();
        let opened = self.source.clone();
        let session = self.runtime.update(cx, |runtime, cx| {
            runtime.open(opened, PlaybackKind::Audio, muted, false, None, cx)
        });
        self.session = Some(session);
        self.return_applied = false;
        self.command_error = None;
        self.snapshot = PlaybackSnapshot::default();
        self.snapshot.status = PlaybackStatus::Loading;
        self.interpolate_playhead = false;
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
        cx.notify();
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let looping = !self.snapshot.looping;
        self.runtime
            .update(cx, |runtime, cx| runtime.set_looping(session, looping, cx));
        cx.notify();
    }

    fn cycle_rate(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let rate = rate_step(self.snapshot.rate);
        self.runtime
            .update(cx, |runtime, cx| runtime.set_rate(session, rate, cx));
        cx.notify();
    }

    fn seek_fraction(&mut self, fraction: f32, cx: &mut Context<Self>) {
        let duration = self.duration().unwrap_or_default();
        let nanos = duration.as_secs_f64() * f64::from(fraction.clamp(0., 1.)) * 1_000_000_000.;
        let target = Duration::from_nanos(nanos.round().clamp(0., u64::MAX as f64) as u64);
        self.seek_to(target, cx);
    }

    fn seek_by(&mut self, forward: bool, cx: &mut Context<Self>) {
        let target = seek_target(
            self.snapshot.position,
            Duration::new(5, 0),
            forward,
            self.duration(),
        );
        self.seek_to(target, cx);
    }

    fn seek_to(&mut self, target: Duration, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        if self
            .runtime
            .update(cx, |runtime, cx| {
                runtime.seek(session, target, SeekMode::Accurate, cx)
            })
            .is_some()
        {
            self.snapshot.position = target;
            self.interpolate_playhead = false;
            cx.notify();
        }
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handler) = self.on_retry.clone() {
            handler(window, cx);
            return;
        }
        self.reopen(cx);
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

    fn current_alert(&self) -> Option<PlaybackAlert> {
        self.snapshot
            .error
            .as_ref()
            .or(self.command_error.as_ref())
            .and_then(PlaybackAlert::for_error)
    }

    fn render_alert(&self, alert: &PlaybackAlert, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let tone = match alert.tone {
            PlaybackAlertTone::Info => StatusTone::Info,
            PlaybackAlertTone::Warning => StatusTone::Warning,
        };
        let message_key = alert.message;
        let banner = InlineAlert::new(
            child_id(&self.id, "alert"),
            SharedString::from(t!(message_key).into_owned()),
        )
        .tone(tone);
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

    fn render_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let playing = self.snapshot.status == PlaybackStatus::Playing;
        let position = self.snapshot.position;
        let time = transport_timecode(position, self.duration());
        let play_label: SharedString = if playing {
            t!("media.player.pause").into_owned().into()
        } else {
            t!("media.player.play").into_owned().into()
        };
        let play =
            action_button_sized(child_id(&self.id, "play"), true, TRANSPORT_CONTROL_SIZE, cx)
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
        let time_label = typography(div(), TypographyRole::Metadata, size, cx)
            .text_color(theme.colors.text.secondary)
            .whitespace_nowrap()
            .flex_shrink_0()
            .child(time);
        let looping = self.snapshot.looping;
        let loop_label: SharedString = t!("media.player.loop").into_owned().into();
        let loop_button = selected_control(
            action_button_sized(child_id(&self.id, "loop"), true, TRANSPORT_CONTROL_SIZE, cx)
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
        let mute_button =
            action_button_sized(child_id(&self.id, "mute"), true, TRANSPORT_CONTROL_SIZE, cx)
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
        let rate_text: SharedString =
            t!("media.player.rate", rate = rate_label(self.snapshot.rate))
                .into_owned()
                .into();
        let rate_button = action_button(child_id(&self.id, "rate"), true, cx)
            .with_size(TRANSPORT_CONTROL_SIZE)
            .flex_shrink_0()
            .ghost()
            .label(rate_text)
            .tooltip(t!("media.player.speed").into_owned())
            .on_click(cx.listener(|this, _, _, cx| this.cycle_rate(cx)));
        let leading = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .child(play)
            .child(time_label);
        let trailing = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .child(loop_button)
            .child(mute_button)
            .child(rate_button);
        FloatingToolbar::new(child_id(&self.id, "toolbar"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.style.space.section_gap)
                    .child(leading)
                    .child(trailing),
            )
            .into_any_element()
    }
}

impl Render for AudioPlayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let alert = self.current_alert();
        let alert_element = alert.as_ref().map(|alert| self.render_alert(alert, cx));
        let controls = self.render_controls(cx);
        let waveform = Waveform::new(child_id(&self.id, "waveform"), self.peaks.clone())
            .enabled(self.duration().is_some())
            .viewer_height()
            .progress(self.progress())
            .playhead(self.interpolate_playhead)
            .on_seek(cx.listener(|this, fraction, _, cx| {
                this.seek_fraction(*fraction, cx);
            }));
        let session = self.session.is_some();
        div()
            .id(self.id.clone())
            .relative()
            .w_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.on_key_down(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.style.space.control_gap)
                    .px(theme.style.space.panel_padding)
                    .py(theme.style.space.control_gap)
                    .when(session, |element| {
                        element.child(
                            div()
                                .w_full()
                                .child(waveform)
                                .child(div().w_full().flex().justify_center().child(controls)),
                        )
                    })
                    .when_some(alert_element, |element, alert| {
                        element.child(div().w_full().child(alert))
                    }),
            )
    }
}

fn advances_playhead(previous: &PlaybackSnapshot, current: &PlaybackSnapshot) -> bool {
    previous.status == PlaybackStatus::Playing
        && current.status == PlaybackStatus::Playing
        && previous.revision == current.revision
        && current.position > previous.position
}

pub struct MiniPlayer {
    runtime: Entity<PlaybackRuntime>,
    focus: FocusHandle,
    present: bool,
    last_active: Option<MiniPlayerContent>,
    _observe: Subscription,
}

#[derive(Clone, Debug)]
struct MiniPlayerContent {
    status: PlaybackStatus,
    position: Duration,
    duration: Option<Duration>,
    label: SharedString,
}

impl PartialEq for MiniPlayerContent {
    fn eq(&self, other: &Self) -> bool {
        self.status == other.status
            && self.position.as_secs() == other.position.as_secs()
            && self.duration == other.duration
            && self.label == other.label
    }
}

impl Eq for MiniPlayerContent {}

fn mini_player_content(runtime: &PlaybackRuntime) -> Option<MiniPlayerContent> {
    let session = runtime.current_kind(PlaybackKind::Audio)?;
    let snapshot = session.snapshot();
    matches!(
        snapshot.status,
        PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Ended
    )
    .then(|| MiniPlayerContent {
        status: snapshot.status,
        position: snapshot.position,
        duration: snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration),
        label: session.source().label_ref().clone(),
    })
}

impl MiniPlayer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let runtime = PlaybackState::ensure(cx);
        let last_active = mini_player_content(runtime.read(cx));
        let observe = cx.observe(&runtime, |this, runtime, cx| {
            let current = mini_player_content(runtime.read(cx));
            let present = current.is_some();
            if this.present != present || (present && current != this.last_active) {
                this.present = present;
                if present {
                    this.last_active = current;
                }
                cx.notify();
            }
        });
        let focus = cx.focus_handle();
        Self {
            runtime,
            focus,
            present: last_active.is_some(),
            last_active,
            _observe: observe,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn visible(&self, _cx: &App) -> bool {
        self.last_active.is_some()
    }

    pub fn resume(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.audio_session(cx) else {
            return;
        };
        let status = self
            .runtime
            .read(cx)
            .session(session)
            .map(|entry| entry.snapshot().status);
        match status {
            Some(PlaybackStatus::Playing) => {
                self.runtime
                    .update(cx, |runtime, cx| runtime.pause(session, cx));
            }
            Some(PlaybackStatus::Paused | PlaybackStatus::Ready | PlaybackStatus::Ended) => {
                self.runtime
                    .update(cx, |runtime, cx| runtime.play(session, cx));
            }
            Some(PlaybackStatus::Idle | PlaybackStatus::Loading | PlaybackStatus::Error) | None => {
            }
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.audio_session(cx) else {
            return;
        };
        self.runtime
            .update(cx, |runtime, cx| runtime.close(session, cx));
        cx.notify();
    }

    fn audio_session(&self, cx: &App) -> Option<SessionId> {
        self.runtime
            .read(cx)
            .current_kind(PlaybackKind::Audio)
            .map(|session| session.id())
    }

    fn return_to_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.audio_session(cx) else {
            return;
        };
        let action = self.runtime.read(cx).return_action(session);
        if let Some(action) = action {
            action(window, cx);
        }
    }
}

impl Render for MiniPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let present = self.present;
        let presence = window.use_keyed_state("media-mini-player-presence", cx, |window, cx| {
            let state = TransitionState::default();
            state.sample(
                0.,
                transition_policy(
                    MotionDuration::Instant,
                    MotionEasing::Linear,
                    MotionChannel::Opacity,
                    cx,
                ),
                window,
                cx,
            );
            state
        });
        let policy = transition_policy(
            if !window.is_window_active() {
                MotionDuration::Instant
            } else if present {
                MotionDuration::Normal
            } else {
                MotionDuration::Fast
            },
            if present {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
            MotionChannel::Opacity,
            cx,
        );
        let progress = presence
            .read(cx)
            .clone()
            .sample(if present { 1. } else { 0. }, policy, window, cx)
            .value;
        let Some(content) = &self.last_active else {
            return div().hidden().into_any_element();
        };
        if !present && progress <= 0. {
            let entity = cx.entity().downgrade();
            return div()
                .h_0()
                .on_children_prepainted(move |_, window, cx| {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        if let Some(entity) = entity.upgrade() {
                            entity.update(cx, |this, cx| {
                                if !this.present && this.last_active.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    });
                })
                .into_any_element();
        }
        let playing = content.status == PlaybackStatus::Playing;
        let duration = content.duration;
        let position = Duration::new(content.position.as_secs(), 0);
        let label = content.label.clone();
        let offset = if cx.reduce_motion() {
            gpui::Pixels::ZERO
        } else {
            theme.style.motion.distance_medium * (1. - progress)
        };
        let time = transport_timecode(position, duration);
        let compact = scaled(theme.style.layout.workspace_status_bar_height, cx);
        let play_label: SharedString = if playing {
            t!("media.player.pause").into_owned().into()
        } else {
            t!("media.player.play").into_owned().into()
        };
        let close_label: SharedString = t!("media.player.close_mini").into_owned().into();
        h_flex()
            .id("media-mini-player")
            .relative()
            .top(offset)
            .opacity(progress)
            .h(theme.style.layout.workspace_status_bar_height)
            .w_full()
            .min_w_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.control_padding_x)
            .child(
                action_button("media-mini-player-play", present, cx)
                    .ghost()
                    .icon(if playing {
                        concept(Concept::Pause)
                    } else {
                        concept(Concept::Run)
                    })
                    .h(compact)
                    .min_w(compact)
                    .px_0()
                    .tooltip(play_label.clone())
                    .accessibility_label(play_label)
                    .on_click(cx.listener(|this, _, _, cx| this.resume(cx))),
            )
            .child(
                action_button("media-mini-player-name", present, cx)
                    .ghost()
                    .label(label)
                    .h(compact)
                    .tooltip(t!("media.player.return_to_source").into_owned())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.return_to_source(window, cx);
                    })),
            )
            .child(
                typography(
                    div(),
                    TypographyRole::Metadata,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .flex_shrink_0()
                .child(time),
            )
            .child(
                action_button("media-mini-player-close", present, cx)
                    .ghost()
                    .icon(concept(Concept::Close))
                    .h(compact)
                    .min_w(compact)
                    .px_0()
                    .tooltip(close_label.clone())
                    .accessibility_label(close_label)
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .into_any_element()
    }
}

fn child_id(base: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(base.clone()), SharedString::from(name))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::super::playback::PlaybackOrigin;
    use super::super::waveform::{
        bar_amplitude, bar_count, clamp_progress, seek_fraction, source_bin_range,
    };
    use super::*;
    use crate::design::media::playback::test_support;
    use gpui::AppContext as _;
    use gpui::TestAppContext;
    use gpui::px;
    use gpui::test::TestWindowExt as _;

    #[test]
    fn waveform_seeks_and_paint_reuses_peaks() {
        let peaks: Arc<[f32]> = Arc::from(vec![0., 1., -1., 0.5, 0., -0.25, 0.75, 0.]);
        let before = Arc::strong_count(&peaks);
        let bars = bar_count(px(12.));
        assert_eq!(bars, 4);
        let mut next = 0;
        for bar in 0..bars {
            let range = source_bin_range(bar, bars, peaks.len() / 2).expect("range");
            assert!(!range.is_empty());
            assert_eq!(range.start, next);
            next = range.end;
        }
        assert_eq!(next, peaks.len() / 2);
        for bar in 0..bar_count(px(960.)) {
            let range = source_bin_range(bar, bar_count(px(960.)), peaks.len() / 2).expect("range");
            assert!(range.start < peaks.len() / 2);
            assert!(range.end <= peaks.len() / 2);
        }
        assert_eq!(Arc::strong_count(&peaks), before);
        assert_eq!(bar_amplitude(&peaks, 0..1), 1.);
        assert_eq!(bar_amplitude(&peaks, 1..2), 1.);
        assert_eq!(bar_amplitude(&peaks, 2..3), 0.25);
        assert_eq!(bar_amplitude(&peaks, 3..4), 0.75);
        assert_eq!(clamp_progress(2.), 1.);
        assert_eq!(clamp_progress(f32::NAN), 0.);
        assert_eq!(seek_fraction(px(50.), px(100.)), Some(0.5));
        assert_eq!(seek_fraction(px(-5.), px(100.)), Some(0.));
        assert_eq!(seek_fraction(px(150.), px(100.)), Some(1.));
        assert!(seek_fraction(px(1.), px(0.)).is_none());
        assert_eq!(bar_count(px(0.)), 0);
        assert_eq!(bar_count(px(300.)), 100);
    }

    struct AudioHost {
        player: Entity<AudioPlayer>,
    }

    #[test]
    fn playhead_interpolates_only_forward_reports_during_playback() {
        let mut previous = PlaybackSnapshot::default();
        previous.status = PlaybackStatus::Playing;
        let mut current = previous.clone();
        current.position = Duration::from_secs(1);
        assert!(advances_playhead(&previous, &current));
        assert!(!advances_playhead(&current, &previous));
        current.revision += 1;
        assert!(!advances_playhead(&previous, &current));
        current.revision = previous.revision;
        current.status = PlaybackStatus::Paused;
        assert!(!advances_playhead(&previous, &current));
    }

    #[test]
    fn mini_player_content_compares_at_displayed_second_granularity() {
        let content = |position| MiniPlayerContent {
            status: PlaybackStatus::Playing,
            position,
            duration: Some(Duration::new(130, 0)),
            label: "voice.wav".into(),
        };
        assert_eq!(
            content(Duration::new(42, 0)),
            content(Duration::new(42, 750_000_000))
        );
        assert_ne!(
            content(Duration::new(42, 999_000_000)),
            content(Duration::new(43, 0))
        );
    }

    impl Render for AudioHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.player.clone()
        }
    }

    #[gpui_kit::test]
    fn play_on_ready_starts_audio_and_toggles(cx: &mut TestAppContext) {
        cx.update(test_support::install_theme);
        let (_runtime, fake) = cx.update(test_support::install);
        let (host, window) = cx.add_window_view(|window, cx| {
            let player = cx.new(|cx| {
                AudioPlayer::new(
                    "node-audio",
                    PlaybackSource::new("/media/theme.wav").origin(PlaybackOrigin::Audio),
                    window,
                    cx,
                )
                .play_on_ready()
            });
            AudioHost { player }
        });
        let player = window.update(|_, cx| host.read(cx).player.clone());
        window.run_until_parked();
        let session = window
            .update(|_, cx| player.read(cx).session())
            .expect("audio session");
        fake.complete_open(
            session,
            Ok(test_support::audio_metadata(Some(Duration::new(30, 0)))),
        );
        window.run_until_parked();
        assert_eq!(
            window.update(|_, cx| player.read(cx).snapshot().status),
            PlaybackStatus::Playing
        );
        window.update(|_, cx| player.update(cx, |player, cx| player.toggle_transport(cx)));
        window.run_until_parked();
        assert_eq!(
            window.update(|_, cx| player.read(cx).snapshot().status),
            PlaybackStatus::Paused
        );
    }

    #[gpui_kit::test]
    fn paused_mini_player_resumes_and_closes(cx: &mut TestAppContext) {
        cx.update(test_support::install_theme);
        let (runtime, fake) = cx.update(test_support::install);
        let mut source = PlaybackSource::new("/media/voice.wav");
        source = source.origin(super::super::playback::PlaybackOrigin::Audio);
        let session = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(source, PlaybackKind::Audio, false, false, None, cx)
            })
        });
        fake.complete_open(
            session,
            Ok(test_support::audio_metadata(Some(Duration::new(130, 0)))),
        );
        cx.run_until_parked();
        cx.update(|cx| runtime.update(cx, |runtime, cx| runtime.play(session, cx)));
        fake.advance(Duration::new(42, 0));
        cx.run_until_parked();
        cx.update(|cx| runtime.update(cx, |runtime, cx| runtime.pause(session, cx)));
        cx.run_until_parked();
        let (mini, window) = cx.add_window_view(|_, cx| MiniPlayer::new(cx));
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        let motion = window.update(|_, cx| cx.global::<AppTheme>().style.motion);
        window.background_executor.advance_clock(motion.normal);
        window.update(|window, cx| window.render_frame(cx));
        assert!(window.update(|_, cx| mini.read(cx).visible(cx)));
        let compact = window.update(|_, cx| {
            cx.global::<AppTheme>()
                .style
                .layout
                .workspace_status_bar_height
        });
        window.update(|window, _| {
            for id in ["media-mini-player-play", "media-mini-player-close"] {
                let bounds = window.find(id).bounds();
                assert_eq!(bounds.size.height, compact, "{id} height");
                assert!(bounds.size.width >= compact, "{id} hit area");
            }
            assert!(window.find("media-mini-player-name").bounds().size.height <= compact);
        });
        window.update(|_, cx| mini.update(cx, |mini, cx| mini.resume(cx)));
        window.run_until_parked();
        assert_eq!(
            window.update(|_, cx| runtime
                .read(cx)
                .session(session)
                .map(|s| s.snapshot().status)),
            Some(PlaybackStatus::Playing)
        );
        window.update(|_, cx| mini.update(cx, |mini, cx| mini.close(cx)));
        window.run_until_parked();
        assert!(window.update(|_, cx| runtime.read(cx).session(session).is_none()));
        assert!(window.update(|_, cx| mini.read(cx).visible(cx)));
        window.update(|window, cx| window.render_frame(cx));
        window.background_executor.advance_clock(motion.fast);
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        assert!(!window.update(|_, cx| mini.read(cx).visible(cx)));
    }
}
