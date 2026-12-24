extern crate gpui_kit as gpui;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui::base::TestTextExt as _;
use gpui::component::{Disableable, Icon, Sizable, Size, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, ElementId, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::frame::MediaFrame;
use crate::design::ActionButton;
use crate::design::generative_art::{ArtTone, GenerativeArt};
use crate::design::status::StatusTone;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

const AMBIENT_BREATH_STEPS: usize = 8;
const CANVAS_AMBIENT_VARIABLE: &str = "OPENFLOW_CANVAS_AMBIENT";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AmbientMotion {
    #[default]
    Off,
    Paused,
    Stepped,
}

pub(crate) fn canvas_ambient_allowed() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| {
        ambient_setting_allows(std::env::var(CANVAS_AMBIENT_VARIABLE).ok().as_deref())
    })
}

fn ambient_setting_allows(value: Option<&str>) -> bool {
    value
        .map(str::trim)
        .is_none_or(|value| value != "0" && !value.eq_ignore_ascii_case("false"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GenerationStatus {
    #[default]
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
    ResultUnknown,
}

impl GenerationStatus {
    pub fn from_task_state(state: &app::TaskState) -> Self {
        match state {
            app::TaskState::Queued => Self::Queued,
            app::TaskState::Running => Self::Running,
            app::TaskState::Succeeded => Self::Succeeded,
            app::TaskState::Failed(_) => Self::Failed,
            app::TaskState::Cancelled => Self::Cancelled,
            app::TaskState::Interrupted => Self::Interrupted,
            app::TaskState::ResultUnknown(_) => Self::ResultUnknown,
            _ => Self::Interrupted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationAction {
    Cancel,
    Retry,
    Regenerate,
    Open,
    Check,
    Details,
    Variants,
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GenerationPresentation {
    pub tone: StatusTone,
    pub caption: Option<SharedString>,
    pub actions: Vec<GenerationAction>,
}

pub(crate) fn clamp_progress(progress: Option<f32>) -> Option<f32> {
    progress
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0., 1.))
}

pub(crate) fn generation_aspect(aspect: f32) -> f32 {
    if aspect.is_finite() && aspect > 0. {
        aspect
    } else {
        1.
    }
}

pub(crate) fn generation_presentation(
    status: GenerationStatus,
    elapsed: Duration,
    position: Option<u32>,
    reason: Option<&SharedString>,
) -> GenerationPresentation {
    match status {
        GenerationStatus::Queued => GenerationPresentation {
            tone: StatusTone::Neutral,
            caption: Some(
                match position {
                    Some(position) => {
                        rust_i18n::t!("media.generation.position", position = position)
                    }
                    None => rust_i18n::t!("media.generation.queued"),
                }
                .into_owned()
                .into(),
            ),
            actions: vec![GenerationAction::Cancel],
        },
        GenerationStatus::Running => GenerationPresentation {
            tone: StatusTone::Running,
            caption: Some(if elapsed.is_zero() {
                rust_i18n::t!("media.generation.running")
                    .into_owned()
                    .into()
            } else {
                rust_i18n::t!(
                    "media.generation.elapsed",
                    elapsed = crate::format::elapsed(elapsed)
                )
                .into_owned()
                .into()
            }),
            actions: vec![GenerationAction::Cancel],
        },
        GenerationStatus::Succeeded => GenerationPresentation {
            tone: StatusTone::Success,
            caption: None,
            actions: vec![
                GenerationAction::Open,
                GenerationAction::Regenerate,
                GenerationAction::Variants,
            ],
        },
        GenerationStatus::Failed => {
            GenerationPresentation {
                tone: StatusTone::Danger,
                caption: Some(reason.cloned().unwrap_or_else(|| {
                    rust_i18n::t!("media.generation.failed").into_owned().into()
                })),
                actions: vec![GenerationAction::Retry, GenerationAction::Details],
            }
        }
        GenerationStatus::Cancelled => GenerationPresentation {
            tone: StatusTone::Neutral,
            caption: Some(
                rust_i18n::t!("media.generation.cancelled")
                    .into_owned()
                    .into(),
            ),
            actions: vec![GenerationAction::Regenerate],
        },
        GenerationStatus::Interrupted => GenerationPresentation {
            tone: StatusTone::Warning,
            caption: Some(
                rust_i18n::t!("media.generation.interrupted")
                    .into_owned()
                    .into(),
            ),
            actions: vec![GenerationAction::Retry],
        },
        GenerationStatus::ResultUnknown => GenerationPresentation {
            tone: StatusTone::Warning,
            caption: Some(
                rust_i18n::t!("media.generation.unknown")
                    .into_owned()
                    .into(),
            ),
            actions: vec![GenerationAction::Check, GenerationAction::Retry],
        },
    }
}

fn action_label(action: GenerationAction) -> SharedString {
    match action {
        GenerationAction::Cancel => rust_i18n::t!("media.generation.cancel"),
        GenerationAction::Retry => rust_i18n::t!("media.generation.retry"),
        GenerationAction::Regenerate => rust_i18n::t!("media.generation.regenerate"),
        GenerationAction::Open => rust_i18n::t!("media.generation.open"),
        GenerationAction::Check => rust_i18n::t!("media.generation.check"),
        GenerationAction::Details => rust_i18n::t!("media.generation.details"),
        GenerationAction::Variants => rust_i18n::t!("media.generation.variants"),
    }
    .into_owned()
    .into()
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct GenerationFrame {
    id: ElementId,
    aspect: f32,
    status: GenerationStatus,
    elapsed: Duration,
    progress: Option<f32>,
    seed: u64,
    position: Option<u32>,
    result: Option<MediaFrame>,
    ambient: AmbientMotion,
    compact: bool,
    reason: Option<SharedString>,
    disabled: bool,
    size: Option<Size>,
    on_cancel: Option<Rc<ClickHandler>>,
    on_retry: Option<Rc<ClickHandler>>,
    on_open: Option<Rc<ClickHandler>>,
    on_check: Option<Rc<ClickHandler>>,
    on_details: Option<Rc<ClickHandler>>,
    on_variants: Option<Rc<ClickHandler>>,
}

impl GenerationFrame {
    pub fn new(id: impl Into<ElementId>, aspect: f32) -> Self {
        Self {
            id: id.into(),
            aspect,
            status: GenerationStatus::default(),
            elapsed: Duration::ZERO,
            progress: None,
            seed: 0,
            position: None,
            result: None,
            ambient: AmbientMotion::default(),
            compact: false,
            reason: None,
            disabled: false,
            size: None,
            on_cancel: None,
            on_retry: None,
            on_open: None,
            on_check: None,
            on_details: None,
            on_variants: None,
        }
    }

    pub fn status(mut self, status: GenerationStatus) -> Self {
        self.status = status;
        self
    }

    pub fn elapsed(mut self, elapsed: Duration) -> Self {
        self.elapsed = elapsed;
        self
    }

    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    pub fn position(mut self, position: Option<u32>) -> Self {
        self.position = position;
        self
    }

    pub fn result(mut self, frame: MediaFrame) -> Self {
        self.result = Some(frame);
        self
    }

    pub fn ambient(mut self, ambient: AmbientMotion) -> Self {
        self.ambient = ambient;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn reason(mut self, reason: impl Into<SharedString>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn on_retry(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_retry = Some(Rc::new(handler));
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    pub fn on_check(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_check = Some(Rc::new(handler));
        self
    }

    pub fn on_details(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_details = Some(Rc::new(handler));
        self
    }

    pub fn on_variants(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_variants = Some(Rc::new(handler));
        self
    }
}

impl Sizable for GenerationFrame {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for GenerationFrame {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

fn handler_for<'a>(
    action: GenerationAction,
    on_cancel: &'a Option<Rc<ClickHandler>>,
    on_retry: &'a Option<Rc<ClickHandler>>,
    on_open: &'a Option<Rc<ClickHandler>>,
    on_check: &'a Option<Rc<ClickHandler>>,
    on_details: &'a Option<Rc<ClickHandler>>,
    on_variants: &'a Option<Rc<ClickHandler>>,
) -> Option<&'a Rc<ClickHandler>> {
    match action {
        GenerationAction::Cancel => on_cancel.as_ref(),
        GenerationAction::Retry | GenerationAction::Regenerate => on_retry.as_ref(),
        GenerationAction::Open => on_open.as_ref(),
        GenerationAction::Check => on_check.as_ref(),
        GenerationAction::Details => on_details.as_ref(),
        GenerationAction::Variants => on_variants.as_ref(),
    }
}

impl RenderOnce for GenerationFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let GenerationFrame {
            id,
            aspect,
            status,
            elapsed,
            progress,
            seed,
            position,
            result,
            ambient,
            compact,
            reason,
            disabled,
            size,
            on_cancel,
            on_retry,
            on_open,
            on_check,
            on_details,
            on_variants,
        } = self;
        let theme = cx.global::<AppTheme>().clone();
        let size = size.unwrap_or(theme.style.default_size);
        let aspect = generation_aspect(aspect);
        let presentation = generation_presentation(status, elapsed, position, reason.as_ref());
        let ambient = if window.is_window_active() && motion::allows_ambient(cx) {
            ambient
        } else {
            AmbientMotion::Off
        };
        let decorated = ambient != AmbientMotion::Off;
        let progress = clamp_progress(progress);
        let shows_result = status == GenerationStatus::Succeeded && result.is_some();
        let active = window.is_window_active();
        let observation = window.use_keyed_state((id.clone(), "observed-running"), cx, |_, _| {
            Rc::new(Cell::new(None::<RunningLayer>))
        });
        let observation = observation.read(cx).clone();
        let previous = observation.get().filter(|_| active);
        let revealing = shows_result && previous.is_some();
        let result_opacity = motion::transition(
            (id.clone(), "result-fade"),
            if shows_result { 1. } else { 0. },
            if revealing {
                MotionDuration::Slow
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Enter,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let placeholder_opacity = motion::transition(
            (id.clone(), "placeholder-fade"),
            if shows_result { 0. } else { 1. },
            if revealing {
                MotionDuration::Fast
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Exit,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let reveal = motion::transition(
            (id.clone(), "result-reveal"),
            if shows_result { 1. } else { 0. },
            if revealing {
                MotionDuration::Slow
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Enter,
            MotionChannel::Spatial,
            window,
            cx,
        );
        let smooth_progress = progress
            .filter(|_| status == GenerationStatus::Running)
            .map(|target| {
                motion::transition(
                    (id.clone(), "progress-fill"),
                    target,
                    if active {
                        MotionDuration::Normal
                    } else {
                        MotionDuration::Instant
                    },
                    MotionEasing::Move,
                    MotionChannel::Spatial,
                    window,
                    cx,
                )
                .clamp(0., 1.)
            });
        let content: AnyElement = match status {
            GenerationStatus::Succeeded => result.map_or_else(
                || placeholder_icon(&theme).into_any_element(),
                |result| {
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(gpui::relative(0.92 + 0.08 * reveal))
                        .overflow_hidden()
                        .opacity(result_opacity)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .aspect_ratio(aspect)
                                .child(result),
                        )
                        .into_any_element()
                },
            ),
            GenerationStatus::Queued if decorated => ambient_art(
                ElementId::NamedChild(Arc::new(id.clone()), "queued-breath".into()),
                seed,
                ambient,
                0.26,
                0.24,
                &theme,
            ),
            GenerationStatus::Queued => placeholder_icon(&theme).into_any_element(),
            GenerationStatus::Running => div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .when(decorated, |layer| {
                    layer.child(ambient_art(
                        ElementId::NamedChild(Arc::new(id.clone()), "running-breath".into()),
                        seed,
                        ambient,
                        0.14,
                        0.12,
                        &theme,
                    ))
                })
                .child(caption_text(
                    &theme,
                    size,
                    cx,
                    rust_i18n::t!("media.generation.running").into_owned(),
                ))
                .into_any_element(),
            GenerationStatus::Interrupted | GenerationStatus::ResultUnknown => {
                Icon::new(crate::design::icons::status(StatusTone::Warning))
                    .size(px(16.))
                    .text_color(theme.colors.status.warning)
                    .into_any_element()
            }
            GenerationStatus::Failed => Icon::new(crate::design::icons::status(StatusTone::Danger))
                .size(px(16.))
                .text_color(theme.colors.status.danger)
                .into_any_element(),
            GenerationStatus::Cancelled => placeholder_icon(&theme).into_any_element(),
        };
        let retired =
            previous.filter(|_| status == GenerationStatus::Succeeded && placeholder_opacity > 0.);
        let next_observation = observed_running(
            status,
            RunningLayer {
                seed,
                ambient: decorated,
                progress: smooth_progress,
            },
            previous,
            !shows_result || result_opacity < 1. || reveal < 1.,
        );
        let area = div()
            .id(id.clone())
            .relative()
            .w_full()
            .aspect_ratio(aspect)
            .overflow_hidden()
            .rounded(theme.style.radius.sm)
            .bg(match status {
                GenerationStatus::Failed => theme.danger_surface().into(),
                _ => theme.media_checker_base(),
            })
            .flex()
            .items_center()
            .justify_center()
            .when_some(retired, |area, old| {
                area.child(old.render(placeholder_opacity, &theme, size, cx))
            })
            .when(retired.is_none() || shows_result, |area| {
                area.child(content)
            })
            .when_some(smooth_progress, |area, progress| {
                area.child(progress_fill(progress, &theme))
            })
            .when(revealing && reveal > 0. && reveal < 1., |area| {
                area.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme.style.radius.sm)
                        .border(theme.style.focus_ring_width())
                        .border_color(theme.accent_glow())
                        .opacity(1. - (2. * reveal - 1.).abs()),
                )
            });
        let mut footer = v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .items_center();
        if let Some(caption) = presentation.caption {
            footer = footer.child(caption_text(&theme, size, cx, caption).text_color(
                match presentation.tone {
                    StatusTone::Danger => theme.colors.status.danger,
                    StatusTone::Warning => theme.colors.status.warning,
                    _ => theme.colors.text.secondary,
                },
            ));
        }
        let actions: Vec<ActionButton> = presentation
            .actions
            .iter()
            .filter_map(|action| {
                let handler = handler_for(
                    *action,
                    &on_cancel,
                    &on_retry,
                    &on_open,
                    &on_check,
                    &on_details,
                    &on_variants,
                )?;
                let handler = handler.clone();
                let enabled = !disabled;
                Some(
                    crate::design::action_button(
                        ElementId::NamedChild(
                            std::sync::Arc::new(id.clone()),
                            SharedString::from(format!("{action:?}")),
                        ),
                        enabled,
                        cx,
                    )
                    .label(action_label(*action))
                    .on_click(move |event, window, cx| handler(event, window, cx)),
                )
            })
            .collect();
        let has_actions = !actions.is_empty();
        if has_actions {
            footer = footer.child(
                gpui::component::h_flex()
                    .gap(theme.style.space.control_gap)
                    .children(actions),
            );
        }
        let mut frame = v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .on_children_prepainted(move |bounds, window, _| {
                let visible = active
                    && bounds
                        .first()
                        .is_some_and(|area| area.intersects(&window.content_mask().bounds));
                observation.set(if visible { next_observation } else { None });
            })
            .child(area);
        if !compact && (status != GenerationStatus::Succeeded || has_actions) {
            frame = frame.child(footer);
        }
        frame
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RunningLayer {
    seed: u64,
    ambient: bool,
    progress: Option<f32>,
}

impl RunningLayer {
    fn render(self, opacity: f32, theme: &AppTheme, size: Size, cx: &App) -> gpui::Div {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
            .when(self.ambient, |layer| {
                layer.child(
                    div().absolute().inset_0().opacity(0.26).child(
                        GenerativeArt::new(self.seed)
                            .tone(ArtTone::Soft)
                            .size_full()
                            .rounded(theme.style.radius.sm),
                    ),
                )
            })
            .child(caption_text(
                theme,
                size,
                cx,
                rust_i18n::t!("media.generation.running").into_owned(),
            ))
            .when_some(self.progress, |layer, progress| {
                layer.child(progress_fill(progress, theme))
            })
    }
}

fn observed_running(
    status: GenerationStatus,
    running: RunningLayer,
    previous: Option<RunningLayer>,
    reveal_pending: bool,
) -> Option<RunningLayer> {
    match status {
        GenerationStatus::Running => Some(running),
        GenerationStatus::Succeeded if reveal_pending => previous,
        GenerationStatus::Queued
        | GenerationStatus::Succeeded
        | GenerationStatus::Failed
        | GenerationStatus::Cancelled
        | GenerationStatus::Interrupted
        | GenerationStatus::ResultUnknown => None,
    }
}

fn ambient_art(
    id: ElementId,
    seed: u64,
    ambient: AmbientMotion,
    rest: f32,
    swing: f32,
    theme: &AppTheme,
) -> AnyElement {
    let layer = div().absolute().inset_0().child(
        GenerativeArt::new(seed)
            .tone(ArtTone::Soft)
            .size_full()
            .rounded(theme.style.radius.sm),
    );
    match ambient {
        AmbientMotion::Off | AmbientMotion::Paused => {
            layer.opacity(rest + swing / 2.).into_any_element()
        }
        AmbientMotion::Stepped => layer
            .with_animation(
                id,
                Animation::new(theme.style.motion.slow * 4)
                    .repeat_synced()
                    .with_steps(AMBIENT_BREATH_STEPS),
                move |layer, progress| {
                    let wave = (progress * std::f32::consts::PI).sin();
                    layer.opacity(rest + swing * wave)
                },
            )
            .into_any_element(),
    }
}

fn progress_fill(progress: f32, theme: &AppTheme) -> gpui::Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(theme.style.border.width * 4.)
        .bg(theme.colors.surface.sunken)
        .child(
            div()
                .h_full()
                .w(gpui::relative(progress))
                .bg(theme.accent_gradient()),
        )
}

fn caption_text(
    theme: &AppTheme,
    size: Size,
    cx: &App,
    text: impl Into<SharedString>,
) -> gpui::base::ObservedTextElement<gpui::Div> {
    let text: SharedString = text.into();
    crate::design::typography(div(), TypographyRole::Caption, size, cx)
        .text_color(theme.colors.text.secondary)
        .test_text(text.clone())
        .child(text)
}

fn placeholder_icon(theme: &AppTheme) -> Icon {
    Icon::new(crate::design::icons::concept(
        crate::design::icons::Concept::Generate,
    ))
    .size(px(16.))
    .text_color(theme.colors.text.muted)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::test::TestWindowExt as _;
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, px};
    use theme::{ThemePreference, ThemeRegistry};

    use super::*;

    struct GenerationHost {
        status: GenerationStatus,
        disabled: bool,
        cancels: Rc<Cell<usize>>,
        retries: Rc<Cell<usize>>,
    }

    impl Render for GenerationHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cancels = self.cancels.clone();
            let retries = self.retries.clone();
            div().w(px(400.)).child(
                GenerationFrame::new("gen", 1.)
                    .status(self.status)
                    .disabled(self.disabled)
                    .on_cancel(move |_, _, _| cancels.set(cancels.get() + 1))
                    .on_retry(move |_, _, _| retries.set(retries.get() + 1)),
            )
        }
    }

    struct AmbientHost {
        ambient: AmbientMotion,
        renders: Rc<Cell<usize>>,
    }

    impl Render for AmbientHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            div()
                .w(px(400.))
                .children(["first", "second", "third"].map(|id| {
                    GenerationFrame::new(id, 16. / 9.)
                        .status(GenerationStatus::Running)
                        .ambient(self.ambient)
                        .compact(true)
                }))
        }
    }

    fn install_theme(cx: &mut App) {
        gpui::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    #[gpui_kit::test]
    fn ambient_frames_share_a_low_render_rate_and_pause_without_renders(cx: &mut TestAppContext) {
        cx.update(install_theme);
        cx.update(|cx| cx.set_reduce_motion(false));
        let renders_per_second = |cx: &mut TestAppContext, ambient: AmbientMotion| {
            let renders = Rc::new(Cell::new(0));
            let (_, window) = cx.add_window_view({
                let renders = renders.clone();
                move |_, _| AmbientHost { ambient, renders }
            });
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
            renders.set(0);
            for _ in 0..50 {
                window
                    .cx
                    .background_executor
                    .advance_clock(Duration::from_millis(20));
                window.run_until_parked();
            }
            renders.get()
        };
        let stepped = renders_per_second(cx, AmbientMotion::Stepped);
        assert!((1..=10).contains(&stepped), "stepped renders: {stepped}");
        assert_eq!(renders_per_second(cx, AmbientMotion::Paused), 0);
        assert_eq!(renders_per_second(cx, AmbientMotion::Off), 0);
    }

    #[test]
    fn ambient_setting_is_on_unless_explicitly_disabled() {
        for enabled in [None, Some(""), Some("1"), Some("true")] {
            assert!(ambient_setting_allows(enabled), "{enabled:?}");
        }
        for disabled in ["0", "false", "FALSE", " 0 "] {
            assert!(!ambient_setting_allows(Some(disabled)), "{disabled}");
        }
    }

    #[test]
    fn queued_or_unmounted_results_have_no_running_layer_to_reveal() {
        let running = RunningLayer {
            seed: 7,
            ambient: true,
            progress: Some(0.8),
        };
        let queued = observed_running(GenerationStatus::Queued, running, None, false);
        assert_eq!(
            observed_running(GenerationStatus::Succeeded, running, queued, true),
            None
        );
        let observed = observed_running(GenerationStatus::Running, running, None, false);
        assert_eq!(
            observed_running(GenerationStatus::Succeeded, running, observed, true),
            Some(running)
        );
        assert_eq!(
            observed_running(GenerationStatus::Succeeded, running, observed, false),
            None
        );
        assert_eq!(
            observed_running(GenerationStatus::Failed, running, observed, true),
            None
        );
    }

    #[gpui_kit::test]
    fn generation_actions_fire_once_and_never_on_disabled(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let cancels = Rc::new(Cell::new(0));
        let retries = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| GenerationHost {
            status: GenerationStatus::Running,
            disabled: false,
            cancels: cancels.clone(),
            retries: retries.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
        });
        assert_eq!(cancels.get(), 1);
        assert_eq!(retries.get(), 0);
        let enabled_retries = Rc::new(Cell::new(0));
        let (_, retry_window) = cx.add_window_view(|_, _| GenerationHost {
            status: GenerationStatus::Failed,
            disabled: false,
            cancels: Rc::new(Cell::new(0)),
            retries: enabled_retries.clone(),
        });
        retry_window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
        });
        assert_eq!(enabled_retries.get(), 1);
        let disabled_retries = Rc::new(Cell::new(0));
        let (_, disabled_window) = cx.add_window_view(|_, _| GenerationHost {
            status: GenerationStatus::Failed,
            disabled: true,
            cancels: Rc::new(Cell::new(0)),
            retries: disabled_retries.clone(),
        });
        disabled_window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
        });
        assert_eq!(disabled_retries.get(), 0);
    }

    #[test]
    fn generation_presentations_cover_all_seven_task_states() {
        let cases = [
            (
                GenerationStatus::Queued,
                StatusTone::Neutral,
                vec![GenerationAction::Cancel],
            ),
            (
                GenerationStatus::Running,
                StatusTone::Running,
                vec![GenerationAction::Cancel],
            ),
            (
                GenerationStatus::Succeeded,
                StatusTone::Success,
                vec![
                    GenerationAction::Open,
                    GenerationAction::Regenerate,
                    GenerationAction::Variants,
                ],
            ),
            (
                GenerationStatus::Failed,
                StatusTone::Danger,
                vec![GenerationAction::Retry, GenerationAction::Details],
            ),
            (
                GenerationStatus::Cancelled,
                StatusTone::Neutral,
                vec![GenerationAction::Regenerate],
            ),
            (
                GenerationStatus::Interrupted,
                StatusTone::Warning,
                vec![GenerationAction::Retry],
            ),
            (
                GenerationStatus::ResultUnknown,
                StatusTone::Warning,
                vec![GenerationAction::Check, GenerationAction::Retry],
            ),
        ];
        for (status, tone, actions) in cases {
            let presentation = generation_presentation(status, Duration::ZERO, None, None);
            assert_eq!(presentation.tone, tone);
            assert_eq!(presentation.actions, actions);
        }
        let queued =
            generation_presentation(GenerationStatus::Queued, Duration::ZERO, Some(3), None);
        assert!(queued.caption.is_some());
        let running =
            generation_presentation(GenerationStatus::Running, Duration::new(12, 0), None, None);
        assert!(running.caption.is_some());
    }

    #[test]
    fn progress_is_absent_for_nan_and_clamped_out_of_range() {
        assert_eq!(clamp_progress(Some(f32::NAN)), None);
        assert_eq!(clamp_progress(Some(f32::INFINITY)), None);
        assert_eq!(clamp_progress(Some(-1.)), Some(0.));
        assert_eq!(clamp_progress(Some(2.)), Some(1.));
        assert_eq!(clamp_progress(None), None);
    }

    #[test]
    fn requested_aspect_is_preserved_and_invalid_aspect_is_square() {
        assert_eq!(generation_aspect(16. / 9.), 16. / 9.);
        assert_eq!(generation_aspect(0.), 1.);
        assert_eq!(generation_aspect(-1.), 1.);
        assert_eq!(generation_aspect(f32::NAN), 1.);
    }
}
