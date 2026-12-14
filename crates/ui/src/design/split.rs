use std::cmp::Reverse;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{
    ResizablePanel, ResizableState, Side, StyledExt as _, h_flex, h_resizable, resizable_panel,
    v_flex, v_resizable,
};
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Div, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Point, Position, RenderOnce, SharedString, Style,
    StyleRefinement, Styled, Window, div, px, relative,
};
use theme::AppTheme;

use crate::motion::{MotionChannel, transition_asymmetric};

type PersistHandler = dyn Fn(&[Pixels], &mut App);

const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);
const SETTLED_THRESHOLD: f32 = 0.001;
const PANEL_FADE_FLOOR: f32 = 0.25;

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

    fn fit(&self) -> PanelFit {
        PanelFit {
            width: f32::from(self.width()),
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
struct PanelMotion {
    progress: f32,
    opacity: f32,
    full_width: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelTransition {
    SettledHidden,
    SettledVisible,
    Entering,
    Exiting,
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

fn slot_extent(extent: Pixels, progress: f32) -> Pixels {
    px(f32::from(extent) * progress.clamp(0., 1.))
}

fn panel_opacity(progress: f32) -> f32 {
    (PANEL_FADE_FLOOR + (1. - PANEL_FADE_FLOOR) * progress.clamp(0., 1.)).clamp(0., 1.)
}

fn transition_slot(
    axis: Axis,
    panel: &mut SplitPanel,
    motion: PanelMotion,
    panel_gap: Pixels,
) -> Option<Div> {
    if motion.progress <= SETTLED_THRESHOLD {
        return None;
    }
    let content_extent = (motion.full_width - panel_gap).max(px(0.));
    let mut inner = div()
        .flex_shrink_0()
        .opacity(motion.opacity)
        .id(panel.key.clone());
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
    .flex_shrink_0()
    .overflow_hidden();
    outer = match axis {
        Axis::Horizontal => outer
            .w(slot_extent(motion.full_width, motion.progress))
            .h_full(),
        Axis::Vertical => outer
            .h(slot_extent(motion.full_width, motion.progress))
            .w_full(),
    };
    let outer = match (axis, panel.side.is_left()) {
        (Axis::Horizontal, true) => outer.justify_end().pr(gap),
        (Axis::Horizontal, false) => outer.justify_start().pl(gap),
        (Axis::Vertical, true) => outer.justify_end().pb(gap),
        (Axis::Vertical, false) => outer.justify_start().pt(gap),
    };
    Some(outer.child(inner))
}

impl RenderOnce for AppSplit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let panel_gap = theme.style.space.panel_gap;
        let available = self.available.unwrap_or(match self.axis {
            Axis::Horizontal => window.viewport_size().width,
            Axis::Vertical => window.viewport_size().height,
        });
        let center_min = self.main.as_ref().map_or(Pixels::ZERO, |main| main.0);
        let fits: Vec<PanelFit> = self.panels.iter().map(SplitPanel::fit).collect();
        let widths = fit_panels(f32::from(available), f32::from(center_min), &fits);
        let axis = self.axis;
        let mut panels = self.panels;
        let main = self.main;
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
        let live_sizes = self.state.read(cx).sizes().clone();
        let mut motions = Vec::with_capacity(panels.len());
        let mut settled = true;
        for (index, panel) in panels.iter().enumerate() {
            let target = widths.get(index).copied().flatten().map(px);
            let target_visible = target.is_some();
            let target_width = target.unwrap_or_else(|| panel.width());
            let width_state = window.use_keyed_state(
                format!("{}:{}:split-collapse-width", self.id, panel.key),
                cx,
                |_, _| target_width,
            );
            let progress = transition_asymmetric(
                format!("{}:{}:split-collapse", self.id, panel.key),
                target_visible,
                MotionChannel::Spatial,
                window,
                cx,
            );
            let opacity = transition_asymmetric(
                format!("{}:{}:split-collapse-opacity", self.id, panel.key),
                target_visible,
                MotionChannel::Opacity,
                window,
                cx,
            );
            let transition = panel_transition(target_visible, progress);
            if transition == PanelTransition::SettledVisible {
                let live = kit_indices[index]
                    .and_then(|kit_index| live_sizes.get(kit_index))
                    .copied()
                    .filter(|size| *size > px(0.));
                let next = live.unwrap_or(target_width);
                if *width_state.read(cx) != next {
                    width_state.update(cx, |width, _| *width = next);
                }
            } else if transition == PanelTransition::SettledHidden
                && *width_state.read(cx) != target_width
            {
                width_state.update(cx, |width, _| *width = target_width);
            }
            settled &= matches!(
                transition,
                PanelTransition::SettledVisible | PanelTransition::SettledHidden
            );
            motions.push(PanelMotion {
                progress,
                opacity: panel_opacity(opacity),
                full_width: *width_state.read(cx),
            });
        }
        let persist = self.persist.clone();
        let style = self.style;
        if settled {
            let mut defaults: Vec<Option<f32>> = Vec::with_capacity(panels.len() + 1);
            let mut kit_panels: Vec<ResizablePanel> = Vec::with_capacity(panels.len() + 1);
            for &index in &leading {
                defaults.push(panels[index].default.map(f32::from));
                let width = widths.get(index).copied().flatten().map(px);
                let visible = width.is_some();
                let mut kit = kit_panel(&mut panels[index], width);
                kit = match (axis, visible) {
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
                let width = widths.get(index).copied().flatten().map(px);
                let visible = width.is_some();
                let mut kit = kit_panel(&mut panels[index], width);
                kit = match (axis, visible) {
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
            div()
                .relative()
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(group)
                .child(observer)
                .refine_style(&style)
        } else {
            let mut row = match axis {
                Axis::Horizontal => h_flex(),
                Axis::Vertical => v_flex(),
            };
            row = row.size_full().min_w_0().min_h_0();
            for &index in &leading {
                if let Some(slot) =
                    transition_slot(axis, &mut panels[index], motions[index], panel_gap)
                {
                    row = row.child(slot);
                }
            }
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .size_full()
                    .child(main.map_or_else(|| div().into_any_element(), |main| main.1)),
            );
            for &index in &trailing {
                if let Some(slot) =
                    transition_slot(axis, &mut panels[index], motions[index], panel_gap)
                {
                    row = row.child(slot);
                }
            }
            div()
                .relative()
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(row)
                .refine_style(&style)
        }
    }
}

fn kit_panel(panel: &mut SplitPanel, width: Option<Pixels>) -> ResizablePanel {
    let mut kit = resizable_panel()
        .size(width.unwrap_or_else(|| panel.width()))
        .fixed()
        .size_range(panel.range.clone())
        .visible(width.is_some());
    if let Some(child) = panel.child.take() {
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
) -> Option<usize> {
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
    for &index in visible.iter().take(visible.len().saturating_sub(1)) {
        offset += sizes[index];
        if f32::from(pointer - offset).abs() <= 4. {
            return Some(index);
        }
    }
    None
}

fn reset_target(defaults: &[Option<f32>], divider: usize) -> Option<(usize, f32)> {
    if let Some(width) = defaults.get(divider).copied().flatten() {
        return Some((divider, width));
    }
    defaults
        .get(divider + 1)
        .copied()
        .flatten()
        .map(|width| (divider + 1, width))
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
            let Some(divider) = divider_index(axis, bounds, &sizes, event.position) else {
                return;
            };
            let Some((index, default)) = reset_target(&defaults, divider) else {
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

    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::base::ResizableState;
    use gpui_kit::{AppContext as _, Axis, Bounds, TestAppContext, point, px, size};
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        PanelFit, PanelTransition, PersistHandler, divider_index, fit_panels, panel_opacity,
        panel_transition, reset_target, schedule_persist, slot_extent,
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
            Some(0)
        );
        assert_eq!(
            divider_index(Axis::Horizontal, bounds, &sizes, point(px(630.), px(300.))),
            Some(1)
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
            Some(0)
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
        assert_eq!(reset_target(&defaults, 0), Some((0, 232.)));
        assert_eq!(reset_target(&defaults, 1), Some((2, 400.)));
        assert_eq!(reset_target(&defaults, 2), Some((2, 400.)));
    }

    #[test]
    fn a_divider_without_a_default_has_nothing_to_restore() {
        assert_eq!(reset_target(&[None, None], 0), None);
        assert_eq!(reset_target(&[], 0), None);
    }

    #[test]
    fn panel_state_separates_settled_panels_from_ones_that_are_still_moving() {
        assert_eq!(
            panel_transition(true, 1.),
            PanelTransition::SettledVisible
        );
        assert_eq!(
            panel_transition(true, 0.999),
            PanelTransition::SettledVisible
        );
        assert_eq!(panel_transition(true, 0.5), PanelTransition::Entering);
        assert_eq!(panel_transition(true, 0.), PanelTransition::Entering);
        assert_eq!(
            panel_transition(false, 0.),
            PanelTransition::SettledHidden
        );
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
    fn a_sliding_panel_keeps_a_fade_floor_until_it_is_gone() {
        assert_eq!(panel_opacity(1.), 1.);
        assert_eq!(panel_opacity(2.), 1.);
        assert_eq!(panel_opacity(0.), 0.25);
        assert_eq!(panel_opacity(-1.), 0.25);
        assert!(panel_opacity(0.) < panel_opacity(0.5));
        assert!(panel_opacity(0.5) < panel_opacity(1.));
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
