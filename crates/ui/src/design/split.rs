use std::cmp::Reverse;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{
    ResizablePanel, ResizableState, Side, StyledExt as _, h_flex, h_resizable, resizable_panel,
    v_flex, v_resizable,
};
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Div, Element, ElementId, Entity, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Point, Position, RenderOnce, SharedString, Style,
    StyleRefinement, Styled, Window, div, px, relative,
};
use theme::AppTheme;

use crate::motion::{MotionChannel, MotionDuration, MotionEasing, transition};

type PersistHandler = dyn Fn(&[Pixels], &mut App);

const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);
const SETTLED_THRESHOLD: f32 = 0.001;

pub struct SplitPanel {
    key: SharedString,
    side: Side,
    default: Option<Pixels>,
    range: Range<Pixels>,
    collapsed: bool,
    priority: u8,
    child: Option<AnyElement>,
    style: StyleRefinement,
}

impl SplitPanel {
    pub fn new(key: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            side: Side::Left,
            default: None,
            range: px(0.)..Pixels::MAX,
            collapsed: false,
            priority: 0,
            child: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    pub fn default(mut self, width: impl Into<Pixels>) -> Self {
        self.default = Some(width.into());
        self
    }

    pub fn range(mut self, range: Range<Pixels>) -> Self {
        self.range = range;
        self
    }

    pub fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    pub fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.child = Some(child.into_any_element());
        self
    }

    fn width(&self) -> Pixels {
        self.default.unwrap_or(self.range.start)
    }

    fn fit(&self, width: Pixels) -> PanelFit {
        PanelFit {
            width: f32::from(width),
            min: f32::from(self.range.start),
            max: f32::from(self.range.end),
            priority: self.priority,
            collapsed: self.collapsed,
        }
    }
}

impl Styled for SplitPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelFit {
    width: f32,
    min: f32,
    max: f32,
    priority: u8,
    collapsed: bool,
}

#[derive(IntoElement)]
pub struct AppSplit {
    id: SharedString,
    axis: Axis,
    state: Entity<ResizableState>,
    main: Option<(Pixels, AnyElement)>,
    panels: Vec<SplitPanel>,
    available: Option<Pixels>,
    persist: Option<Rc<PersistHandler>>,
    style: StyleRefinement,
}

impl AppSplit {
    pub fn horizontal(id: impl Into<SharedString>, state: &Entity<ResizableState>) -> Self {
        Self::new(id, Axis::Horizontal, state)
    }

    pub fn vertical(id: impl Into<SharedString>, state: &Entity<ResizableState>) -> Self {
        Self::new(id, Axis::Vertical, state)
    }

    fn new(id: impl Into<SharedString>, axis: Axis, state: &Entity<ResizableState>) -> Self {
        Self {
            id: id.into(),
            axis,
            state: state.clone(),
            main: None,
            panels: Vec::new(),
            available: None,
            persist: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn main(mut self, min: impl Into<Pixels>, content: impl IntoElement) -> Self {
        self.main = Some((min.into(), content.into_any_element()));
        self
    }

    pub fn panel(mut self, panel: SplitPanel) -> Self {
        self.panels.push(panel);
        self
    }

    pub fn available(mut self, available: impl Into<Pixels>) -> Self {
        self.available = Some(available.into());
        self
    }

    pub fn on_persist(mut self, handler: impl Fn(&[Pixels], &mut App) + 'static) -> Self {
        self.persist = Some(Rc::new(handler));
        self
    }
}

impl Styled for AppSplit {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelWidth {
    remembered: Pixels,
    default: Pixels,
    previous: PanelTransition,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelMotion {
    progress: f32,
    full_width: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelTransition {
    SettledHidden,
    SettledVisible,
    Entering,
    Exiting,
}

#[derive(Clone, Copy)]
struct PanelOverlayStyle {
    surface: Hsla,
    border_width: Pixels,
    border_color: Hsla,
}

fn panel_transition(target_visible: bool, progress: f32) -> PanelTransition {
    if !target_visible {
        if progress <= SETTLED_THRESHOLD {
            PanelTransition::SettledHidden
        } else {
            PanelTransition::Exiting
        }
    } else if progress >= 1. - SETTLED_THRESHOLD {
        PanelTransition::SettledVisible
    } else {
        PanelTransition::Entering
    }
}

fn panel_motion_spec(
    target_visible: bool,
    window_active: bool,
    reduce_motion: bool,
) -> (MotionDuration, MotionEasing) {
    if !window_active || reduce_motion {
        return (
            MotionDuration::Instant,
            if target_visible {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
        );
    }
    if target_visible {
        (MotionDuration::Emphasis, MotionEasing::Enter)
    } else {
        (MotionDuration::Normal, MotionEasing::Exit)
    }
}

fn overlay_present(transition: PanelTransition, progress: f32) -> bool {
    match transition {
        PanelTransition::SettledHidden | PanelTransition::SettledVisible => false,
        PanelTransition::Entering => true,
        PanelTransition::Exiting => progress > SETTLED_THRESHOLD,
    }
}

fn slot_extent(extent: Pixels, progress: f32) -> Pixels {
    px(f32::from(extent) * progress.clamp(0., 1.))
}

fn update_panel_memory(
    state: &Entity<PanelWidth>,
    remembered: Pixels,
    previous: PanelTransition,
    next_remembered: Pixels,
    next_previous: PanelTransition,
    window: &mut Window,
    cx: &mut App,
) {
    if remembered != next_remembered || previous != next_previous {
        let state = state.clone();
        window.defer(cx, move |_, cx| {
            state.update(cx, |memory, _| {
                memory.remembered = next_remembered;
                memory.previous = next_previous;
            });
        });
    }
}

fn live_panel_width(size: Pixels, range: &Range<Pixels>) -> Option<Pixels> {
    (size > px(0.) && size >= range.start && size <= range.end).then_some(size)
}

fn overlay_hairline(axis: Axis, side: Side, style: PanelOverlayStyle) -> Div {
    let line = match axis {
        Axis::Horizontal => div().top_0().bottom_0().w(style.border_width),
        Axis::Vertical => div().left_0().right_0().h(style.border_width),
    };
    let line = match (axis, side.is_left()) {
        (Axis::Horizontal, true) => line.right_0(),
        (Axis::Horizontal, false) => line.left_0(),
        (Axis::Vertical, true) => line.bottom_0(),
        (Axis::Vertical, false) => line.top_0(),
    };
    line.absolute().bg(style.border_color)
}

fn transition_slot(
    axis: Axis,
    panel: &mut SplitPanel,
    transition: PanelTransition,
    motion: PanelMotion,
    panel_gap: Pixels,
    overlay_style: PanelOverlayStyle,
) -> Option<Div> {
    if !overlay_present(transition, motion.progress) {
        return None;
    }
    let content_extent = (motion.full_width - panel_gap).max(px(0.));
    let mut inner = div().flex_shrink_0().id(panel.key.clone());
    inner = match axis {
        Axis::Horizontal => inner.w(content_extent).h_full(),
        Axis::Vertical => inner.h(content_extent).w_full(),
    };
    if let Some(child) = panel.child.take() {
        inner = inner.child(child);
    }
    inner = inner.refine_style(&panel.style);
    let gap = slot_extent(panel_gap, motion.progress);
    let mut outer = match axis {
        Axis::Horizontal => h_flex(),
        Axis::Vertical => v_flex(),
    }
    .absolute()
    .overflow_hidden()
    .occlude()
    .bg(overlay_style.surface);
    outer = match (axis, panel.side.is_left()) {
        (Axis::Horizontal, true) => outer.left_0().top_0().bottom_0(),
        (Axis::Horizontal, false) => outer.right_0().top_0().bottom_0(),
        (Axis::Vertical, true) => outer.top_0().left_0().right_0(),
        (Axis::Vertical, false) => outer.bottom_0().left_0().right_0(),
    };
    outer = match axis {
        Axis::Horizontal => outer.w(slot_extent(motion.full_width, motion.progress)),
        Axis::Vertical => outer.h(slot_extent(motion.full_width, motion.progress)),
    };
    let outer = match (axis, panel.side.is_left()) {
        (Axis::Horizontal, true) => outer.justify_end().pr(gap),
        (Axis::Horizontal, false) => outer.justify_start().pl(gap),
        (Axis::Vertical, true) => outer.justify_end().pb(gap),
        (Axis::Vertical, false) => outer.justify_start().pt(gap),
    };
    Some(
        outer
            .child(inner)
            .child(overlay_hairline(axis, panel.side, overlay_style)),
    )
}

impl RenderOnce for AppSplit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let panel_gap = theme.style.space.panel_gap;
        let overlay_style = PanelOverlayStyle {
            surface: theme.colors.surface.panel,
            border_width: theme.style.border.width,
            border_color: theme.colors.border.subtle,
        };
        let axis = self.axis;
        let mut panels = self.panels;
        let main = self.main;
        let available = self.available.unwrap_or(match axis {
            Axis::Horizontal => window.viewport_size().width,
            Axis::Vertical => window.viewport_size().height,
        });
        let center_min = main.as_ref().map_or(Pixels::ZERO, |main| main.0);
        let leading: Vec<usize> = panels
            .iter()
            .enumerate()
            .filter(|(_, panel)| panel.side.is_left())
            .map(|(index, _)| index)
            .collect();
        let trailing: Vec<usize> = panels
            .iter()
            .enumerate()
            .filter(|(_, panel)| panel.side.is_right())
            .map(|(index, _)| index)
            .collect();
        let mut kit_indices: Vec<Option<usize>> = vec![None; panels.len()];
        for (kit_index, &panel_index) in leading.iter().enumerate() {
            kit_indices[panel_index] = Some(kit_index);
        }
        for (position, &panel_index) in trailing.iter().enumerate() {
            kit_indices[panel_index] = Some(leading.len() + 1 + position);
        }
        let mut width_states = Vec::with_capacity(panels.len());
        let mut remembered_widths = Vec::with_capacity(panels.len());
        let mut previous_transitions = Vec::with_capacity(panels.len());
        let mut fits = Vec::with_capacity(panels.len());
        for panel in &panels {
            let default_width = panel.width();
            let state = window.use_keyed_state(
                format!("{}:{}:split-collapse-width", self.id, panel.key),
                cx,
                |_, _| PanelWidth {
                    remembered: default_width,
                    default: default_width,
                    previous: PanelTransition::SettledVisible,
                },
            );
            let (remembered, previous) = {
                let memory = *state.read(cx);
                if memory.default != default_width {
                    let deferred = state.clone();
                    window.defer(cx, move |_, cx| {
                        deferred.update(cx, |memory, _| {
                            memory.default = default_width;
                            memory.remembered = default_width;
                        });
                    });
                    (default_width, memory.previous)
                } else {
                    (memory.remembered, memory.previous)
                }
            };
            fits.push(panel.fit(remembered));
            remembered_widths.push(remembered);
            previous_transitions.push(previous);
            width_states.push(state);
        }
        let widths = fit_panels(f32::from(available), f32::from(center_min), &fits);
        let live_sizes = self.state.read(cx).sizes().clone();
        let window_active = window.is_window_active();
        let reduce_motion = cx.reduce_motion();
        let mut motions = Vec::with_capacity(panels.len());
        let mut transitions = Vec::with_capacity(panels.len());
        let mut rebuild_kit_state = false;
        for (index, panel) in panels.iter().enumerate() {
            let target = widths.get(index).copied().flatten().map(px);
            let target_visible = target.is_some();
            let (duration, easing) =
                panel_motion_spec(target_visible, window_active, reduce_motion);
            let progress = transition(
                format!("{}:{}:split-collapse", self.id, panel.key),
                if target_visible { 1. } else { 0. },
                duration,
                easing,
                MotionChannel::Spatial,
                window,
                cx,
            );
            let current = panel_transition(target_visible, progress);
            let width_state = &width_states[index];
            let remembered = remembered_widths[index];
            let previous = previous_transitions[index];
            let live = if previous == PanelTransition::SettledVisible {
                kit_indices[index]
                    .and_then(|kit_index| live_sizes.get(kit_index))
                    .copied()
                    .and_then(|size| live_panel_width(size, &panel.range))
            } else {
                None
            };
            let full_width = match current {
                PanelTransition::SettledVisible => live.or(target).unwrap_or(remembered),
                PanelTransition::Entering => target.unwrap_or(remembered),
                PanelTransition::Exiting => live.unwrap_or(remembered),
                PanelTransition::SettledHidden => remembered,
            };
            let next_remembered = match current {
                PanelTransition::SettledHidden => remembered,
                PanelTransition::SettledVisible
                | PanelTransition::Entering
                | PanelTransition::Exiting => full_width,
            };
            if current == PanelTransition::SettledVisible
                && previous != PanelTransition::SettledVisible
            {
                rebuild_kit_state = true;
            }
            update_panel_memory(
                width_state,
                remembered,
                previous,
                next_remembered,
                current,
                window,
                cx,
            );
            transitions.push(current);
            motions.push(PanelMotion {
                progress,
                full_width,
            });
        }
        if rebuild_kit_state {
            self.state.update(cx, |state, _| state.clear());
        }
        let persist = self.persist.clone();
        let style = self.style;
        let mut defaults: Vec<Option<f32>> = Vec::with_capacity(panels.len() + 1);
        let mut kit_panels: Vec<ResizablePanel> = Vec::with_capacity(panels.len() + 1);
        for &index in &leading {
            defaults.push(panels[index].default.map(f32::from));
            let width = settled_width(transitions[index], motions[index].full_width);
            let mut kit = kit_panel(&mut panels[index], width);
            kit = match (axis, width.is_some()) {
                (Axis::Horizontal, true) => kit.pr(panel_gap),
                (Axis::Vertical, true) => kit.pb(panel_gap),
                (Axis::Horizontal | Axis::Vertical, false) => kit,
            };
            kit_panels.push(kit);
        }
        defaults.push(None);
        kit_panels.push(
            resizable_panel()
                .size_range(center_min..Pixels::MAX)
                .child(main.map_or_else(|| div().into_any_element(), |main| main.1)),
        );
        for &index in &trailing {
            defaults.push(panels[index].default.map(f32::from));
            let width = settled_width(transitions[index], motions[index].full_width);
            let mut kit = kit_panel(&mut panels[index], width);
            kit = match (axis, width.is_some()) {
                (Axis::Horizontal, true) => kit.pl(panel_gap),
                (Axis::Vertical, true) => kit.pt(panel_gap),
                (Axis::Horizontal | Axis::Vertical, false) => kit,
            };
            kit_panels.push(kit);
        }
        let group = match axis {
            Axis::Horizontal => h_resizable(self.id.clone()),
            Axis::Vertical => v_resizable(self.id.clone()),
        }
        .with_state(&self.state)
        .children(kit_panels)
        .on_resize(move |state: &Entity<ResizableState>, _window, cx| {
            if let Some(persist) = persist.clone() {
                schedule_persist(state.clone(), persist, PERSIST_DEBOUNCE, cx);
            }
        });
        let observer = SplitObserver {
            axis,
            state: self.state.clone(),
            defaults,
            persist: self.persist,
            delay: PERSIST_DEBOUNCE,
        };
        let mut container = div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(group)
            .child(observer);
        for (index, panel) in panels.iter_mut().enumerate() {
            if let Some(slot) = transition_slot(
                axis,
                panel,
                transitions[index],
                motions[index],
                panel_gap,
                overlay_style,
            ) {
                container = container.child(slot);
            }
        }
        container.refine_style(&style)
    }
}

fn settled_width(transition: PanelTransition, full_width: Pixels) -> Option<Pixels> {
    match transition {
        PanelTransition::SettledVisible => Some(full_width),
        PanelTransition::SettledHidden | PanelTransition::Entering | PanelTransition::Exiting => {
            None
        }
    }
}

fn kit_panel(panel: &mut SplitPanel, width: Option<Pixels>) -> ResizablePanel {
    let mut kit = resizable_panel()
        .size(width.unwrap_or_else(|| panel.width()))
        .fixed()
        .size_range(panel.range.clone())
        .visible(width.is_some());
    if width.is_some()
        && let Some(child) = panel.child.take()
    {
        kit = kit.child(div().id(panel.key.clone()).size_full().child(child));
    }
    kit.refine_style(&panel.style)
}

fn schedule_persist(
    state: Entity<ResizableState>,
    persist: Rc<PersistHandler>,
    delay: Duration,
    cx: &mut App,
) {
    let snapshot = state.read(cx).sizes().clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        let current = cx.update(|cx| state.read(cx).sizes().clone());
        if current == snapshot {
            cx.update(|cx| persist(&current, cx));
        }
    })
    .detach();
}

fn divider_index(
    axis: Axis,
    bounds: Bounds<Pixels>,
    sizes: &[Pixels],
    position: Point<Pixels>,
) -> Option<(usize, usize)> {
    if !bounds.contains(&position) {
        return None;
    }
    let visible: Vec<usize> = sizes
        .iter()
        .enumerate()
        .filter(|(_, size)| f32::from(**size) > 0.)
        .map(|(index, _)| index)
        .collect();
    let mut offset = match axis {
        Axis::Horizontal => bounds.left(),
        Axis::Vertical => bounds.top(),
    };
    let pointer = match axis {
        Axis::Horizontal => position.x,
        Axis::Vertical => position.y,
    };
    for pair in visible.windows(2) {
        let left = pair[0];
        let right = pair[1];
        offset += sizes[left];
        if f32::from(pointer - offset).abs() <= 4. {
            return Some((left, right));
        }
    }
    None
}

fn reset_target(defaults: &[Option<f32>], left: usize, right: usize) -> Option<(usize, f32)> {
    if let Some(width) = defaults.get(left).copied().flatten() {
        return Some((left, width));
    }
    defaults
        .get(right)
        .copied()
        .flatten()
        .map(|width| (right, width))
}

fn fit_panels(available: f32, center_min: f32, panels: &[PanelFit]) -> Vec<Option<f32>> {
    let budget = (available - center_min).max(0.);
    let mut order: Vec<usize> = panels
        .iter()
        .enumerate()
        .filter(|(_, panel)| !panel.collapsed)
        .map(|(index, _)| index)
        .collect();
    order.sort_by_key(|&index| Reverse(panels[index].priority));
    while order.len() > 1 && order.iter().map(|&index| panels[index].min).sum::<f32>() > budget {
        order.pop();
    }
    let mut widths = vec![None; panels.len()];
    for &index in &order {
        let panel = &panels[index];
        widths[index] = Some(panel.width.clamp(panel.min, panel.max));
    }
    let mut overflow = order.iter().filter_map(|&index| widths[index]).sum::<f32>() - budget;
    for &index in order.iter().rev() {
        if overflow <= 0. {
            break;
        }
        let width = widths[index].unwrap_or_default();
        let reduction = (width - panels[index].min).max(0.).min(overflow);
        widths[index] = Some(width - reduction);
        overflow -= reduction;
    }
    widths
}

struct SplitObserver {
    axis: Axis,
    state: Entity<ResizableState>,
    defaults: Vec<Option<f32>>,
    persist: Option<Rc<PersistHandler>>,
    delay: Duration,
}

impl Element for SplitObserver {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let axis = self.axis;
        let state = self.state.clone();
        let defaults = self.defaults.clone();
        let persist = self.persist.clone();
        let delay = self.delay;
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || event.button != MouseButton::Left || event.click_count != 2 {
                return;
            }
            let sizes = state.read(cx).sizes().clone();
            let Some((left, right)) = divider_index(axis, bounds, &sizes, event.position) else {
                return;
            };
            let Some((index, default)) = reset_target(&defaults, left, right) else {
                return;
            };
            state.update(cx, |state, cx| {
                state.resize_panel(index, px(default), window, cx);
            });
            if let Some(persist) = persist.clone() {
                schedule_persist(state.clone(), persist, delay, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::base::{ResizableState, Side};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Axis, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
        ParentElement as _, Pixels, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, div, point, px, size,
    };
    use theme::{MotionTokens, ThemePreference, ThemeRegistry};

    use crate::motion::{MotionDuration, MotionEasing};

    use super::{
        AppSplit, PanelFit, PanelTransition, PersistHandler, SplitPanel, divider_index, fit_panels,
        live_panel_width, overlay_present, panel_motion_spec, panel_transition, reset_target,
        schedule_persist, slot_extent,
    };

    fn side(default: f32, min: f32, max: f32, priority: u8, collapsed: bool) -> PanelFit {
        PanelFit {
            width: default,
            min,
            max,
            priority,
            collapsed,
        }
    }

    fn left(default: f32) -> PanelFit {
        side(default, 180., 420., 1, false)
    }

    fn fitted(available: f32, left: Option<f32>, right: Option<f32>) -> (Option<f32>, Option<f32>) {
        let panels = [
            side(left.unwrap_or(232.), 180., 420., 1, left.is_none()),
            side(right.unwrap_or(400.), 320., 640., 0, right.is_none()),
        ];
        let widths = fit_panels(available, 420., &panels);
        (widths[0], widths[1])
    }

    #[test]
    fn side_panels_keep_their_widths_when_there_is_room() {
        assert_eq!(
            fitted(1280., Some(232.), Some(400.)),
            (Some(232.), Some(400.))
        );
    }

    #[test]
    fn side_panels_shrink_the_agent_first_to_keep_the_canvas_usable() {
        assert_eq!(
            fitted(960., Some(232.), Some(400.)),
            (Some(220.), Some(320.))
        );
        assert_eq!(fitted(960., None, Some(600.)), (None, Some(960. - 420.)));
    }

    #[test]
    fn agent_panel_collapses_when_its_minimum_does_not_fit() {
        assert_eq!(fitted(900., Some(232.), Some(400.)), (Some(232.), None));
    }

    #[test]
    fn an_auto_hidden_panel_returns_when_the_space_returns() {
        assert_eq!(fitted(900., Some(232.), Some(400.)).1, None);
        assert_eq!(fitted(1400., Some(232.), Some(400.)).1, Some(400.));
    }

    #[test]
    fn a_user_collapsed_panel_stays_hidden_when_the_space_returns() {
        let widths = fit_panels(1400., 420., &[left(232.), side(400., 320., 640., 1, true)]);
        assert_eq!(widths, vec![Some(232.), None]);
    }

    #[test]
    fn the_centre_minimum_is_reserved_before_panels_get_their_widths() {
        assert_eq!(fit_panels(600., 420., &[left(232.)]), vec![Some(180.)]);
    }

    #[test]
    fn the_divider_under_the_pointer_is_indexed_by_its_leading_panel() {
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(1000.), px(600.)),
        };
        let sizes = [px(232.), px(400.), px(368.)];
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(232.), px(300.))),
            Some((0, 1))
        );
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(630.), px(300.))),
            Some((1, 2))
        );
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(500.), px(300.))),
            None
        );
        assert_eq!(
            divider_index(
                Axis::Horizontal,
                bounds,
                &[px(232.), px(0.), px(768.)],
                point(px(232.), px(300.))
            ),
            Some((0, 2))
        );
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(232.), px(-40.))),
            None
        );
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(1232.), px(300.))),
            None
        );
    }

    #[test]
    fn a_double_click_restores_the_panel_that_owns_the_divider() {
        let defaults = [Some(232.), None, Some(400.)];
        assert_eq!(reset_target(&defaults, 0, 1), Some((0, 232.)));
        assert_eq!(reset_target(&defaults, 1, 2), Some((2, 400.)));
        assert_eq!(reset_target(&defaults, 2, 3), Some((2, 400.)));
        let collapsed_middle = [None, Some(240.), Some(300.)];
        assert_eq!(reset_target(&collapsed_middle, 0, 2), Some((2, 300.)));
    }

    #[test]
    fn a_divider_without_a_default_has_nothing_to_restore() {
        assert_eq!(reset_target(&[None, None], 0, 1), None);
        assert_eq!(reset_target(&[], 0, 1), None);
    }

    #[test]
    fn panel_state_separates_settled_panels_from_ones_that_are_still_moving() {
        assert_eq!(panel_transition(true, 1.), PanelTransition::SettledVisible);
        assert_eq!(
            panel_transition(true, 0.999),
            PanelTransition::SettledVisible
        );
        assert_eq!(panel_transition(true, 0.5), PanelTransition::Entering);
        assert_eq!(panel_transition(true, 0.), PanelTransition::Entering);
        assert_eq!(panel_transition(false, 0.), PanelTransition::SettledHidden);
        assert_eq!(
            panel_transition(false, 0.001),
            PanelTransition::SettledHidden
        );
        assert_eq!(panel_transition(false, 0.5), PanelTransition::Exiting);
        assert_eq!(panel_transition(false, 1.), PanelTransition::Exiting);
    }

    #[test]
    fn an_animated_slot_grows_with_its_progress_from_zero_to_the_full_extent() {
        let full = px(380.);
        assert_eq!(slot_extent(full, 0.), px(0.));
        assert_eq!(slot_extent(full, 1.), full);
        assert_eq!(slot_extent(full, 2.), full);
        assert_eq!(slot_extent(full, -1.), px(0.));
        let mut previous = px(0.);
        for step in 0..=20 {
            let extent = slot_extent(full, step as f32 / 20.);
            assert!(extent >= previous);
            previous = extent;
        }
        assert_eq!(slot_extent(px(8.), 0.5), px(4.));
    }

    #[test]
    fn a_hidden_panel_slot_width_is_not_taken_as_a_live_width() {
        assert_eq!(live_panel_width(px(0.), &(px(0.)..px(400.))), None);
        assert_eq!(
            live_panel_width(px(120.), &(px(100.)..px(400.))),
            Some(px(120.))
        );
        assert_eq!(live_panel_width(px(88.), &(px(100.)..px(400.))), None);
        assert_eq!(live_panel_width(px(500.), &(px(100.)..px(400.))), None);
    }

    #[test]
    fn entering_overlay_mounts_on_frame_zero_and_exiting_unmounts_once_hidden() {
        assert!(overlay_present(PanelTransition::Entering, 0.));
        assert!(overlay_present(PanelTransition::Entering, 0.5));
        assert!(overlay_present(PanelTransition::Exiting, 0.5));
        assert!(!overlay_present(PanelTransition::Exiting, 0.));
        assert!(!overlay_present(PanelTransition::SettledHidden, 0.));
        assert!(!overlay_present(PanelTransition::SettledVisible, 1.));
    }

    #[test]
    fn reduced_motion_or_inactive_window_finishes_panel_motion_immediately() {
        assert_eq!(
            panel_motion_spec(true, true, true),
            (MotionDuration::Instant, MotionEasing::Enter)
        );
        assert_eq!(
            panel_motion_spec(false, true, true),
            (MotionDuration::Instant, MotionEasing::Exit)
        );
        assert_eq!(
            panel_motion_spec(true, false, false),
            (MotionDuration::Instant, MotionEasing::Enter)
        );
        assert_eq!(
            panel_motion_spec(false, false, false),
            (MotionDuration::Instant, MotionEasing::Exit)
        );
        assert_eq!(
            panel_motion_spec(true, true, false),
            (MotionDuration::Emphasis, MotionEasing::Enter)
        );
        assert_eq!(
            panel_motion_spec(false, true, false),
            (MotionDuration::Normal, MotionEasing::Exit)
        );
    }

    struct SplitHarness {
        state: Entity<ResizableState>,
        left_visible: bool,
        right_visible: bool,
    }

    impl Render for SplitHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .debug_selector(|| "split-test-root".into())
                .child(
                    AppSplit::horizontal("split-render-test", &self.state)
                        .available(px(800.))
                        .main(
                            px(200.),
                            div()
                                .size_full()
                                .debug_selector(|| "split-test-main".into()),
                        )
                        .panel(
                            SplitPanel::new("split-test-left")
                                .side(Side::Left)
                                .default(px(200.))
                                .range(px(100.)..px(400.))
                                .collapsed(!self.left_visible)
                                .child(
                                    div()
                                        .size_full()
                                        .debug_selector(|| "split-test-left-content".into()),
                                ),
                        )
                        .panel(
                            SplitPanel::new("split-test-right")
                                .side(Side::Right)
                                .default(px(160.))
                                .range(px(100.)..px(320.))
                                .collapsed(!self.right_visible)
                                .child(
                                    div()
                                        .size_full()
                                        .debug_selector(|| "split-test-right-content".into()),
                                ),
                        ),
                )
        }
    }

    fn render_frame(window: &mut VisualTestContext) {
        window.update(|window, cx| window.render_frame(cx));
    }

    fn set_panel_open(
        window: &mut VisualTestContext,
        view: &Entity<SplitHarness>,
        left: Option<bool>,
        right: Option<bool>,
    ) {
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                if let Some(left) = left {
                    view.left_visible = left;
                }
                if let Some(right) = right {
                    view.right_visible = right;
                }
                cx.notify();
            });
        });
    }

    #[gpui_kit::test]
    fn animated_panels_keep_the_resizable_group_mounted_and_slide_from_their_edge(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(false);
        });
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (view, window) = cx.add_window_view({
            let state = state.clone();
            move |_, _| SplitHarness {
                state,
                left_visible: false,
                right_visible: false,
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(800.), px(600.)));
            window.bounds_changed(cx);
            window.activate_window();
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        let motion = MotionTokens::default();
        let main_width = |window: &mut VisualTestContext| {
            window
                .debug_bounds("split-test-main")
                .expect("main stays mounted")
                .size
                .width
        };
        let root_left = |window: &mut VisualTestContext| {
            window
                .debug_bounds("split-test-root")
                .expect("root stays mounted")
                .origin
                .x
        };
        assert_eq!(main_width(window), px(800.));
        assert!(window.debug_bounds("split-test-left-content").is_none());
        assert!(window.debug_bounds("split-test-right-content").is_none());

        set_panel_open(window, &view, Some(true), None);
        render_frame(window);
        assert_eq!(main_width(window), px(800.));
        let left_frame_zero = window
            .debug_bounds("split-test-left-content")
            .expect("entering panel mounts on frame zero");
        assert_eq!(left_frame_zero.size.width, px(200.));
        window
            .background_executor
            .advance_clock(motion.emphasis / 2);
        render_frame(window);
        assert_eq!(main_width(window), px(800.));
        let left_root = root_left(window);
        let left_mid = window
            .debug_bounds("split-test-left-content")
            .expect("entering panel stays mounted");
        assert_eq!(left_mid.size.width, px(200.));
        assert!(left_mid.origin.x < left_root);
        window.background_executor.advance_clock(motion.emphasis);
        render_frame(window);
        assert_eq!(main_width(window), px(600.));
        let left_root = root_left(window);
        let left_settled = window
            .debug_bounds("split-test-left-content")
            .expect("settled panel uses its resizable slot");
        assert_eq!(left_settled.origin.x, left_root);
        assert_eq!(left_settled.size.width, px(200.));

        set_panel_open(window, &view, None, Some(true));
        render_frame(window);
        assert_eq!(main_width(window), px(600.));
        assert!(window.debug_bounds("split-test-right-content").is_some());
        window
            .background_executor
            .advance_clock(motion.emphasis / 2);
        render_frame(window);
        assert_eq!(main_width(window), px(600.));
        let left_root = root_left(window);
        let right_mid = window
            .debug_bounds("split-test-right-content")
            .expect("trailing panel stays mounted");
        assert_eq!(right_mid.size.width, px(160.));
        assert!(right_mid.origin.x > left_root + px(600.));
        window.background_executor.advance_clock(motion.emphasis);
        render_frame(window);
        assert_eq!(main_width(window), px(440.));
        let left_root = root_left(window);
        let right_settled = window
            .debug_bounds("split-test-right-content")
            .expect("settled trailing panel uses its resizable slot");
        assert_eq!(right_settled.origin.x, left_root + px(640.));
        assert_eq!(right_settled.size.width, px(160.));

        set_panel_open(window, &view, Some(false), None);
        render_frame(window);
        assert_eq!(main_width(window), px(640.));
        let left_exit_start = window
            .debug_bounds("split-test-left-content")
            .expect("exiting panel renders in its overlay");
        assert_eq!(left_exit_start.size.width, px(200.));
        window.background_executor.advance_clock(motion.normal / 2);
        render_frame(window);
        assert_eq!(main_width(window), px(640.));
        let left_root = root_left(window);
        let left_exit_mid = window
            .debug_bounds("split-test-left-content")
            .expect("exiting panel stays mounted while moving");
        assert_eq!(left_exit_mid.size.width, px(200.));
        assert!(left_exit_mid.origin.x < left_root);
        assert_eq!(
            window
                .debug_bounds("split-test-right-content")
                .expect("right panel stays in its resizable slot")
                .origin
                .x,
            left_root + px(640.)
        );
        window.background_executor.advance_clock(motion.normal);
        render_frame(window);
        assert!(window.debug_bounds("split-test-left-content").is_none());
        assert_eq!(main_width(window), px(640.));

        window.update(|_, cx| cx.set_reduce_motion(true));
        set_panel_open(window, &view, None, Some(false));
        render_frame(window);
        assert!(window.debug_bounds("split-test-right-content").is_none());
        assert_eq!(main_width(window), px(800.));
    }

    #[gpui_kit::test]
    fn remembered_dragged_width_survives_collapse_after_columns_reset(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (view, window) = cx.add_window_view({
            let state = state.clone();
            move |_, _| SplitHarness {
                state,
                left_visible: true,
                right_visible: false,
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(800.), px(600.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        let bounds = |window: &mut VisualTestContext, selector: &'static str| {
            window
                .debug_bounds(selector)
                .expect("split element is mounted")
        };
        assert_eq!(
            bounds(window, "split-test-left-content").size.width,
            px(200.)
        );
        assert_eq!(bounds(window, "split-test-main").size.width, px(600.));
        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(260.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        assert_eq!(
            bounds(window, "split-test-left-content").size.width,
            px(260.)
        );
        assert_eq!(bounds(window, "split-test-main").size.width, px(540.));
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        assert!(window.debug_bounds("split-test-left-content").is_none());
        assert_eq!(bounds(window, "split-test-main").size.width, px(800.));
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            bounds(window, "split-test-left-content").size.width,
            px(260.)
        );
        assert_eq!(bounds(window, "split-test-main").size.width, px(540.));
    }

    struct SidebarReopenHarness {
        state: Entity<ResizableState>,
        left_visible: bool,
        right_visible: bool,
        persist: Option<Rc<PersistHandler>>,
    }

    impl Render for SidebarReopenHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let split = AppSplit::horizontal("sidebar-reopen-test", &self.state)
                .available(px(1000.))
                .main(
                    px(200.),
                    div()
                        .size_full()
                        .debug_selector(|| "sidebar-reopen-main".into()),
                )
                .panel(
                    SplitPanel::new("sidebar-reopen-left")
                        .side(Side::Left)
                        .default(px(260.))
                        .range(px(200.)..px(420.))
                        .collapsed(!self.left_visible)
                        .child(
                            div()
                                .size_full()
                                .debug_selector(|| "sidebar-reopen-left-content".into()),
                        ),
                )
                .panel(
                    SplitPanel::new("sidebar-reopen-right")
                        .side(Side::Right)
                        .default(px(260.))
                        .range(px(200.)..px(420.))
                        .collapsed(!self.right_visible)
                        .child(
                            div()
                                .size_full()
                                .debug_selector(|| "sidebar-reopen-right-content".into()),
                        ),
                );
            let split = match self.persist.clone() {
                Some(persist) => split.on_persist(move |widths, cx| persist(widths, cx)),
                None => split,
            };
            div()
                .size_full()
                .debug_selector(|| "sidebar-reopen-root".into())
                .child(split)
        }
    }

    fn sidebar_bounds_width(window: &mut VisualTestContext, selector: &'static str) -> Pixels {
        window
            .debug_bounds(selector)
            .expect("sidebar element is mounted")
            .size
            .width
    }

    fn sidebar_state_width(
        window: &mut VisualTestContext,
        state: &Entity<ResizableState>,
        index: usize,
    ) -> Pixels {
        window.update(|_, cx| {
            state
                .read(cx)
                .sizes()
                .get(index)
                .copied()
                .expect("sidebar layout slot is measured")
        })
    }

    #[gpui_kit::test]
    fn animated_reopen_restores_remembered_sidebar_widths_on_the_handoff_frame(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(false);
        });
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (view, window) = cx.add_window_view({
            let state = state.clone();
            move |_, _| SidebarReopenHarness {
                state,
                left_visible: true,
                right_visible: true,
                persist: None,
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(1000.), px(600.)));
            window.bounds_changed(cx);
            window.activate_window();
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        let motion = MotionTokens::default();
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(260.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(480.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(260.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(480.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));

        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(320.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(420.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        window
            .background_executor
            .advance_clock(motion.normal + Duration::from_millis(1));
        render_frame(window);
        assert!(window.debug_bounds("sidebar-reopen-left-content").is_none());

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        window
            .background_executor
            .advance_clock(motion.emphasis / 2);
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(740.)
        );
        window.background_executor.advance_clock(motion.emphasis);
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(420.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(420.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(420.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));

        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(380.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(360.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        window
            .background_executor
            .advance_clock(motion.normal + Duration::from_millis(1));
        render_frame(window);
        assert!(window.debug_bounds("sidebar-reopen-left-content").is_none());
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        window
            .background_executor
            .advance_clock(motion.emphasis + Duration::from_millis(1));
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(360.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(360.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
        render_frame(window);
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.right_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        window
            .background_executor
            .advance_clock(motion.normal + Duration::from_millis(1));
        render_frame(window);
        assert!(
            window
                .debug_bounds("sidebar-reopen-right-content")
                .is_none()
        );
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.right_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        window
            .background_executor
            .advance_clock(motion.emphasis + Duration::from_millis(1));
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(360.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(360.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(360.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
    }

    #[gpui_kit::test]
    fn reduced_motion_reopen_restores_remembered_sidebar_widths_after_reset(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (view, window) = cx.add_window_view({
            let state = state.clone();
            move |_, _| SidebarReopenHarness {
                state,
                left_visible: true,
                right_visible: true,
                persist: None,
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(1000.), px(600.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(260.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );

        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(320.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        assert!(window.debug_bounds("sidebar-reopen-left-content").is_none());
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(420.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(420.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
        render_frame(window);
        assert_eq!(sidebar_state_width(window, &state, 0), px(320.));

        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(380.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(360.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));
        render_frame(window);
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));

        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.right_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        assert!(
            window
                .debug_bounds("sidebar-reopen-right-content")
                .is_none()
        );
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.right_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(380.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-main"),
            px(360.)
        );
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-right-content"),
            px(260.)
        );
        assert_eq!(sidebar_state_width(window, &state, 0), px(380.));
        assert_eq!(sidebar_state_width(window, &state, 1), px(360.));
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
        render_frame(window);
        assert_eq!(sidebar_state_width(window, &state, 2), px(260.));
    }

    #[gpui_kit::test]
    fn collapse_and_reopen_preserves_a_pending_dragged_width_for_persistence(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let persisted = Rc::new(RefCell::new(Vec::<Vec<Pixels>>::new()));
        let persist: Rc<PersistHandler> = {
            let persisted = persisted.clone();
            Rc::new(move |widths, _| persisted.borrow_mut().push(widths.to_vec()))
        };
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (view, window) = cx.add_window_view({
            let state = state.clone();
            let persist = persist.clone();
            move |_, _| SidebarReopenHarness {
                state,
                left_visible: true,
                right_visible: false,
                persist: Some(persist),
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(1000.), px(600.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.resize_panel(0, px(320.), window, cx);
            });
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        });
        window.update(|_, cx| {
            schedule_persist(
                state.clone(),
                persist.clone(),
                Duration::from_millis(500),
                cx,
            );
        });
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = false;
                cx.notify();
            });
        });
        render_frame(window);
        window.update(|_, cx| {
            state.update(cx, |state, _| state.clear());
            view.update(cx, |view, cx| {
                view.left_visible = true;
                cx.notify();
            });
        });
        render_frame(window);
        assert_eq!(
            sidebar_bounds_width(window, "sidebar-reopen-left-content"),
            px(320.)
        );
        window.background_executor.advance_clock(Duration::from_millis(600));
        window.run_until_parked();
        let snapshots = persisted.borrow();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0][0], px(320.));
        assert_eq!(snapshots[0][1], px(680.));
    }

    #[gpui_kit::test]
    fn persistence_fires_once_after_the_debounce(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let calls = Rc::new(Cell::new(0));
        let persist: Rc<PersistHandler> = {
            let calls = calls.clone();
            Rc::new(move |_, _| calls.set(calls.get() + 1))
        };
        cx.update(|cx| schedule_persist(state.clone(), persist, Duration::from_millis(500), cx));
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        assert_eq!(calls.get(), 0);
        cx.background_executor
            .advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        assert_eq!(calls.get(), 1);
    }
}
