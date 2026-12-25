use std::cell::RefCell;
use std::cmp::Ordering;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{self, ElementExt as _, StyledExt as _, h_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{
    ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
use gpui_kit::component::tab::{Tab, TabBar, TabVariant as KitTabVariant};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, BoxShadow, ClickEvent, Context, ElementId, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, Interaction, TypographyRole};

use super::icons::{Concept, concept};
use super::{
    DragPreview, IconButton, StatusDot, StatusTone, button_state, projected_kit_size, scaled,
    typography,
};

type TabClick = dyn Fn(&ClickEvent, &mut Window, &mut App);
type TabSelect = dyn Fn(usize, &mut Window, &mut App);
type TabReorder = dyn Fn(usize, usize, &mut Window, &mut App);
type TabContextMenu = dyn Fn(usize, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsVariant {
    #[default]
    Solid,
    Underline,
}

struct TabClose {
    id: ElementId,
    label: SharedString,
    on_click: Box<TabClick>,
}

pub struct TabItem {
    label: SharedString,
    icon: Option<Icon>,
    tooltip: Option<SharedString>,
    suffix: Option<AnyElement>,
    close: Option<TabClose>,
    modified: bool,
    disabled: bool,
    on_click: Option<Rc<TabClick>>,
}

impl TabItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            tooltip: None,
            suffix: None,
            close: None,
            modified: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn closable(
        mut self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.close = Some(TabClose {
            id: id.into(),
            label: label.into(),
            on_click: Box::new(handler),
        });
        self
    }

    pub fn modified(mut self, modified: bool) -> Self {
        self.modified = modified;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    variant: TabsVariant,
    items: Vec<TabItem>,
    selected_index: Option<usize>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    max_width: Option<Pixels>,
    menu: bool,
    menu_label: Option<SharedString>,
    menu_icon: Option<Icon>,
    on_select: Option<Rc<TabSelect>>,
    context_menu: Option<Rc<TabContextMenu>>,
    on_reorder: Option<Rc<TabReorder>>,
    style: StyleRefinement,
}

impl Styled for Tabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            variant: TabsVariant::default(),
            items: Vec::new(),
            selected_index: None,
            prefix: None,
            suffix: None,
            max_width: None,
            menu: false,
            menu_label: None,
            menu_icon: None,
            on_select: None,
            context_menu: None,
            on_reorder: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn item(mut self, item: TabItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn selected_index(mut self, index: Option<usize>) -> Self {
        self.selected_index = index;
        self
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    pub fn max_width(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = Some(width.into());
        self
    }

    pub fn menu(mut self, menu: bool) -> Self {
        self.menu = menu;
        self
    }

    pub fn menu_label(mut self, label: impl Into<SharedString>) -> Self {
        self.menu_label = Some(label.into());
        self
    }

    pub fn menu_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.menu_icon = Some(icon.into());
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn context_menu(
        mut self,
        build: impl Fn(usize, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu
        + 'static,
    ) -> Self {
        self.context_menu = Some(Rc::new(build));
        self
    }

    pub fn on_reorder(
        mut self,
        handler: impl Fn(usize, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_reorder = Some(Rc::new(handler));
        self
    }
}

struct TabDrag {
    from: usize,
}

fn insertion_line(target: usize, from: usize, theme: &AppTheme) -> Option<BoxShadow> {
    let width = theme.style.border.width * 2.;
    let x = match target.cmp(&from) {
        Ordering::Less => width,
        Ordering::Greater => -width,
        Ordering::Equal => return None,
    };
    Some(BoxShadow::new(x, Pixels::ZERO, theme.colors.accent.default).inset())
}

fn tab_menu_id(id: &ElementId) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), "menu".into())
}

fn tab_label_role() -> TypographyRole {
    TypographyRole::Button
}

#[derive(Clone, PartialEq, Eq)]
struct TabWidthKey {
    label: SharedString,
    icon: bool,
    suffix: bool,
}

#[derive(Default)]
struct TabsOverflowState {
    available: Option<Pixels>,
    widths: Vec<(TabWidthKey, Pixels)>,
}

fn tab_strip_gap(variant: TabsVariant, theme: &AppTheme) -> Pixels {
    match variant {
        TabsVariant::Solid => theme.style.layout.workspace_tab_strip_gap,
        TabsVariant::Underline => theme.style.space.section_gap,
    }
}

fn tab_pressed_background(
    theme: &AppTheme,
    variant: TabsVariant,
    selected: bool,
) -> Option<Hsla> {
    match variant {
        TabsVariant::Solid => Some(if selected {
            theme.state_layer(theme.colors.surface.raised, Interaction::Pressed)
        } else {
            theme.colors.state.pressed
        }),
        TabsVariant::Underline => None,
    }
}

fn fit_tab_count(widths: &[Pixels], available: Pixels, gap: Pixels) -> usize {
    let mut used = Pixels::ZERO;
    let mut count = 0;
    for width in widths {
        let needed = if count == 0 { *width } else { *width + gap };
        if used + needed > available {
            break;
        }
        used += needed;
        count += 1;
    }
    count
}

fn visible_tab_range(
    widths: &[Pixels],
    available: Pixels,
    gap: Pixels,
    selected_index: Option<usize>,
) -> Range<usize> {
    if available <= Pixels::ZERO {
        return 0..0;
    }
    let Some(selected) = selected_index.filter(|index| *index < widths.len()) else {
        return 0..fit_tab_count(widths, available, gap);
    };
    let Some(selected_width) = widths.get(selected).copied() else {
        return 0..fit_tab_count(widths, available, gap);
    };
    let mut start = selected;
    let mut end = selected + 1;
    let mut used = selected_width.min(available);
    while start > 0 {
        let Some(width) = widths.get(start - 1).copied() else {
            break;
        };
        if used + width + gap > available {
            break;
        }
        used += width + gap;
        start -= 1;
    }
    while end < widths.len() {
        let Some(width) = widths.get(end).copied() else {
            break;
        };
        if used + width + gap > available {
            break;
        }
        used += width + gap;
        end += 1;
    }
    start..end
}

fn record_tab_size(
    state: &Rc<RefCell<TabsOverflowState>>,
    key: &TabWidthKey,
    width: Pixels,
    window: &mut Window,
) {
    let changed = {
        let mut state = state.borrow_mut();
        match state.widths.iter_mut().find(|(stored, _)| *stored == *key) {
            Some((_, stored)) => {
                if *stored == width {
                    false
                } else {
                    *stored = width;
                    true
                }
            }
            None => {
                state.widths.push((key.clone(), width));
                true
            }
        }
    };
    if changed {
        let view = window.current_view();
        window.on_next_frame(move |_, cx| cx.notify(view));
    }
}

fn activate_tab(
    item_click: Option<&Rc<TabClick>>,
    select: Option<&Rc<TabSelect>>,
    index: usize,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(handler) = item_click {
        handler(event, window, cx);
    }
    if !event.is_middle_click()
        && let Some(handler) = select
    {
        handler(index, window, cx);
    }
}

fn close_control(
    close: TabClose,
    group: SharedString,
    selected: bool,
    modified: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let focus = window
        .use_keyed_state((close.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let show_dot = modified && !focus.is_focused(window);
    let on_click = close.on_click;
    let button = IconButton::new(
        close.id,
        Icon::new(concept(Concept::Close)).text_color(theme.colors.text.muted),
        close.label,
    )
    .with_size(Size::Small)
    .track_focus(&focus)
    .when(modified || !selected, |button| {
        button.reveal_on_hover(group.clone())
    })
    .on_click(move |event, window, cx| {
        cx.stop_propagation();
        on_click(event, window, cx);
    });
    div()
        .relative()
        .flex_shrink_0()
        .when(show_dot, |slot| {
            slot.child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .justify_center()
                    .group_hover(group, |style| style.opacity(0.))
                    .child(StatusDot::new(StatusTone::Warning)),
            )
        })
        .child(button)
        .into_any_element()
}

fn solid_tab_surface(
    tab: base::Tab,
    selected: bool,
    disabled: bool,
    theme: &AppTheme,
) -> base::Tab {
    let hover = theme.colors.state.hover;
    let hover_text = theme.colors.text.primary;
    tab.rounded(theme.style.radius.md)
        .border(theme.style.border.width)
        .border_color(theme.transparent())
        .text_color(if disabled {
            theme.colors.text.muted
        } else if selected {
            theme.colors.text.primary
        } else {
            theme.colors.text.secondary
        })
        .when(selected, |tab| {
            tab.bg(theme.colors.surface.raised)
                .border_color(theme.colors.border.default)
                .shadow(theme.shadow(Elevation::Control))
        })
        .hover(move |style| {
            if selected || disabled {
                style
            } else {
                style.bg(hover).text_color(hover_text)
            }
        })
        .focus_visible(|style| {
            style.shadow(theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel))
        })
}

struct TabBehavior {
    theme: AppTheme,
    variant: TabsVariant,
    reorder: Option<Rc<TabReorder>>,
    overflow: Option<Rc<RefCell<TabsOverflowState>>>,
    border_x: Pixels,
}

impl TabBehavior {
    fn apply<T>(
        &self,
        mut tab: T,
        index: usize,
        key: TabWidthKey,
        selected: bool,
        disabled: bool,
    ) -> T
    where
        T: StatefulInteractiveElement + Styled + ParentElement,
    {
        if disabled {
            tab = tab.opacity(self.theme.style.disabled_opacity());
        } else {
            tab = tab.cursor_default();
            if let Some(pressed) = tab_pressed_background(&self.theme, self.variant, selected) {
                tab = tab.active(move |style| style.bg(pressed));
            }
        }
        if let Some(reorder) = self.reorder.clone().filter(|_| !disabled) {
            let theme = self.theme.clone();
            let drag_label = key.label.clone();
            tab = tab
                .on_drag(TabDrag { from: index }, move |_, _, _, cx| {
                    cx.new(|_| DragPreview::new(drag_label.clone()))
                })
                .drag_over::<TabDrag>(move |style, drag, _, _| {
                    match insertion_line(index, drag.from, &theme) {
                        Some(line) => style.shadow(vec![line]),
                        None => style,
                    }
                })
                .on_drop(move |drag: &TabDrag, window, cx| {
                    reorder(drag.from, index, window, cx);
                });
        }
        if let Some(state) = self.overflow.clone() {
            let border_x = self.border_x;
            tab = tab.on_prepaint(move |bounds, window, _| {
                record_tab_size(&state, &key, bounds.size.width + border_x, window);
            });
        }
        tab
    }
}

struct MenuTab {
    label: SharedString,
    icon: Option<Icon>,
    disabled: bool,
    on_click: Option<Rc<TabClick>>,
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let style = self.style;
        let metrics = theme.style.size_metrics(size);
        let tab_variant = self.variant;
        let select = self.on_select.clone();
        let reorder = self.on_reorder;
        let selected_index = self.selected_index;
        let menu = self.menu;
        let keys = self
            .items
            .iter()
            .map(|item| TabWidthKey {
                label: item.label.clone(),
                icon: item.icon.is_some(),
                suffix: item.suffix.is_some() || item.close.is_some(),
            })
            .collect::<Vec<_>>();
        let overflow = window
            .use_keyed_state((self.id.clone(), "overflow"), cx, |_, _| {
                Rc::new(RefCell::new(TabsOverflowState::default()))
            })
            .read(cx)
            .clone();
        let (available, widths) = {
            let state = overflow.borrow();
            let widths = keys
                .iter()
                .map(|key| {
                    state
                        .widths
                        .iter()
                        .find(|(stored, _)| stored == key)
                        .map(|(_, width)| *width)
                })
                .collect::<Option<Vec<_>>>();
            (state.available, widths)
        };
        let gap = tab_strip_gap(tab_variant, &theme);
        let visible_range = if menu {
            match (available, widths) {
                (Some(available), Some(widths)) => {
                    visible_tab_range(&widths, available, gap, selected_index)
                }
                _ => 0..self.items.len(),
            }
        } else {
            0..self.items.len()
        };
        let visible_start = visible_range.start;
        let visible_end = visible_range.end;
        let selected_position = selected_index
            .filter(|index| (visible_start..visible_end).contains(index))
            .map(|index| index - visible_start)
            .unwrap_or(usize::MAX);
        let tab_max_width = match (self.max_width, available) {
            (Some(limit), Some(available)) if available > Pixels::ZERO => Some(limit.min(available)),
            (Some(limit), _) => Some(limit),
            (None, Some(available)) if menu && available > Pixels::ZERO => Some(available),
            _ => None,
        };
        let (border_x, tab_height) = match tab_variant {
            TabsVariant::Solid => (theme.style.border.width * 2., metrics.tab_height),
            TabsVariant::Underline => (Pixels::ZERO, metrics.tab_underline_height),
        };
        let tab_height = scaled(tab_height, cx);
        let menu_tabs = self
            .items
            .iter()
            .map(|item| MenuTab {
                label: item.label.clone(),
                icon: item.icon.clone(),
                disabled: item.disabled,
                on_click: item.on_click.clone(),
            })
            .collect::<Vec<_>>();
        let item_count = keys.len();
        let behavior = TabBehavior {
            theme: theme.clone(),
            variant: tab_variant,
            reorder,
            overflow: menu.then(|| overflow.clone()),
            border_x,
        };
        let context_menu = self.context_menu;
        let mut solid_tabs = Vec::new();
        let mut underline_tabs = Vec::new();
        for ((index, item), key) in self
            .items
            .into_iter()
            .enumerate()
            .zip(keys)
            .filter(|((index, _), _)| (visible_start..visible_end).contains(index))
        {
            let TabItem {
                label,
                icon,
                tooltip,
                suffix,
                close,
                modified,
                disabled,
                on_click,
            } = item;
            let selected = selected_index == Some(index);
            let group = SharedString::from(format!("{}-tab-{index}", self.id));
            let content = h_flex()
                .id("tab-content")
                .flex_auto()
                .items_center()
                .gap(theme.style.space.control_gap)
                .min_w_0()
                .when_some(tooltip, |content, tooltip| {
                    content.tooltip(move |window, cx| {
                        Tooltip::new(tooltip.clone()).build(window, cx)
                    })
                })
                .when_some(icon, |content, icon| {
                    content.child(
                        icon.with_size(Size::Size(scaled(metrics.icon, cx)))
                            .flex_shrink_0(),
                    )
                })
                .child(
                    typography(div().min_w_0().truncate(), tab_label_role(), size, cx)
                        .child(label.clone()),
                );
            let close = close
                .map(|close| close_control(close, group.clone(), selected, modified, window, cx));
            let trailing = (suffix.is_some() || close.is_some()).then(|| {
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.space.field_detail_gap)
                    .children(suffix)
                    .children(close)
            });
            let select = select.clone();
            let click = (!disabled && (on_click.is_some() || select.is_some())).then_some(
                move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    activate_tab(
                        on_click.as_ref(),
                        select.as_ref(),
                        index,
                        event,
                        window,
                        cx,
                    );
                },
            );
            match tab_variant {
                TabsVariant::Solid => {
                    let trailing_padding = if trailing.is_some() {
                        theme.style.border.width
                    } else {
                        theme.style.space.control_padding_x
                    };
                    let tab = base::Tab::new(index - visible_start)
                        .group(group)
                        .selected(selected)
                        .disabled(disabled)
                        .accessibility_label(label)
                        .set_position(index + 1, item_count)
                        .relative()
                        .flex_shrink_0()
                        .h(tab_height)
                        .when_some(tab_max_width, |tab, width| tab.max_w(width))
                        .pl(theme.style.space.control_padding_x)
                        .pr(trailing_padding)
                        .gap(theme.style.space.field_detail_gap)
                        .child(content)
                        .children(trailing)
                        .when_some(click, |tab, click| tab.on_click(click));
                    let tab = solid_tab_surface(tab, selected, disabled, &theme);
                    let tab = behavior.apply(tab, index, key, selected, disabled);
                    solid_tabs.push(match context_menu.clone() {
                        Some(build) => tab
                            .context_menu(move |menu, window, cx| build(index, menu, window, cx))
                            .into_any_element(),
                        None => tab.into_any_element(),
                    });
                }
                TabsVariant::Underline => {
                    let tab = Tab::new()
                        .group(group)
                        .aria_label(label)
                        .disabled(disabled)
                        .min_h(tab_height)
                        .child(content)
                        .when_some(trailing, |tab, trailing| tab.suffix(trailing))
                        .when_some(click, |tab, click| tab.on_click(click));
                    underline_tabs.push(behavior.apply(tab, index, key, selected, disabled));
                }
            }
        }
        let menu_trigger = menu.then(|| {
            let label: SharedString = self
                .menu_label
                .unwrap_or_else(|| t!("design.tabs.more").into_owned().into());
            let menu_id = tab_menu_id(&self.id);
            let menu_items = menu_tabs;
            let select = select.clone();
            let small = theme.style.size_metrics(Size::Small);
            let height = scaled(small.button_height, cx);
            let menu_icon = self
                .menu_icon
                .unwrap_or_else(|| Icon::new(concept(Concept::More)));
            button_state(Button::new(menu_id), true, false, cx)
                .with_size(projected_kit_size(small))
                .size(height)
                .ghost()
                .icon(menu_icon)
                .accessibility_label(label.clone())
                .tooltip(label)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _window, _cx| {
                    menu = menu.scrollable(true);
                    for (index, tab) in menu_items.iter().enumerate() {
                        let mut item = PopupMenuItem::new(tab.label.clone())
                            .checked(selected_index == Some(index))
                            .disabled(tab.disabled);
                        if let Some(icon) = tab.icon.clone() {
                            item = item.icon(icon);
                        }
                        if !tab.disabled && (tab.on_click.is_some() || select.is_some()) {
                            let item_click = tab.on_click.clone();
                            let select = select.clone();
                            item = item.on_click(move |event, window, cx| {
                                activate_tab(
                                    item_click.as_ref(),
                                    select.as_ref(),
                                    index,
                                    event,
                                    window,
                                    cx,
                                );
                            });
                        }
                        menu = menu.item(item);
                    }
                    menu
                })
        });
        let suffix = match (self.suffix, menu_trigger) {
            (Some(suffix), Some(menu_trigger)) => Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(suffix)
                    .child(menu_trigger)
                    .into_any_element(),
            ),
            (Some(suffix), None) => Some(suffix),
            (None, Some(menu_trigger)) => Some(menu_trigger.into_any_element()),
            (None, None) => None,
        };
        let bleed = match tab_variant {
            TabsVariant::Solid => gap,
            TabsVariant::Underline => Pixels::ZERO,
        };
        let measure = menu.then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_prepaint(move |bounds, window, _| {
                    let width = bounds.size.width - bleed * 2.;
                    let changed = {
                        let mut state = overflow.borrow_mut();
                        if state.available == Some(width) {
                            false
                        } else {
                            state.available = Some(width);
                            true
                        }
                    };
                    if changed {
                        let view = window.current_view();
                        window.on_next_frame(move |_, cx| cx.notify(view));
                    }
                })
        });
        match tab_variant {
            TabsVariant::Solid => base::Tabs::new(self.id)
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .px(theme.style.layout.workspace_tab_strip_padding_x - bleed)
                .gap(gap)
                .bg(theme.colors.surface.panel)
                .border_b(theme.style.border.width)
                .border_color(theme.colors.border.subtle)
                .refine_style(&style)
                .children(self.prefix)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .children(measure)
                        .child(
                            h_flex()
                                .id("tabs-inner")
                                .items_center()
                                .px(bleed)
                                .py(theme.style.space.field_label_gap)
                                .gap(gap)
                                .overflow_x_scroll()
                                .children(solid_tabs),
                        ),
                )
                .children(suffix)
                .into_any_element(),
            TabsVariant::Underline => TabBar::new(self.id)
                .with_variant(KitTabVariant::Underline)
                .with_size(size)
                .flex_shrink_0()
                .when_some(self.prefix, |bar, prefix| bar.prefix(prefix))
                .when_some(suffix, |bar, suffix| bar.suffix(suffix))
                .when_some(measure, |bar, measure| bar.last_empty_space(measure))
                .when_some(tab_max_width, |bar, width| bar.max_width(width))
                .when_some(context_menu, |bar, build| {
                    bar.context_menu(move |index, menu, window, cx| {
                        (build.as_ref())(visible_start + index, menu, window, cx)
                    })
                })
                .selected_index(selected_position)
                .children(underline_tabs)
                .refine_style(&style)
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::component::{Icon, IconName, Root};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, TestSupportExt as _, Window, div,
        px,
    };
    use theme::{AppTheme, Interaction, ThemePreference, ThemeRegistry};

    use super::{
        TabItem, Tabs, TabsVariant, tab_label_role, tab_menu_id, tab_pressed_background,
        visible_tab_range,
    };

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct TabsHost {
        events: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for TabsHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().p(px(8.)).child(
                Tabs::new("tabs-host")
                    .variant(TabsVariant::Solid)
                    .selected_index(Some(0))
                    .menu(true)
                    .menu_label("All tabs")
                    .item(
                        TabItem::new("Canvas")
                            .icon(Icon::new(IconName::Plus)),
                    )
                    .item(
                        TabItem::new("Document")
                            .suffix(div().id("tab-suffix").test_support().w(px(20.)).h(px(16.))),
                    )
                    .item(TabItem::new("Disabled").disabled(true))
                    .on_select({
                        let events = self.events.clone();
                        move |index, _, _| events.borrow_mut().push(index)
                    }),
            )
        }
    }

    #[gpui_kit::test]
    fn solid_tabs_use_the_medium_item_height_and_label_metrics(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| TabsHost {
            events: Rc::new(RefCell::new(Vec::new())),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(0usize).bounds().size.height, px(32.));
            assert_eq!(window.find(1usize).bounds().size.height, px(32.));
            let label = window.find_by_label("Document");
            assert_eq!(label.role(), Some(gpui_kit::Role::Tab));
            assert_eq!(window.find("tab-suffix").bounds().size.width, px(20.));
        });
        let theme = theme();
        let metrics = theme
            .style
            .typography(tab_label_role(), theme.style.default_size);
        assert_eq!(metrics.size, px(14.));
        assert_eq!(metrics.line_height, px(20.));
        assert_eq!(theme.style.size_metrics(theme.style.default_size).icon, px(16.));
    }

    struct UnderlineHost;

    impl Render for UnderlineHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().p(px(8.)).child(
                Tabs::new("tabs-underline")
                    .variant(TabsVariant::Underline)
                    .selected_index(Some(0))
                    .item(TabItem::new("First"))
                    .item(TabItem::new("Second")),
            )
        }
    }

    #[gpui_kit::test]
    fn underline_tabs_use_the_medium_underline_height(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| UnderlineHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(0usize).bounds().size.height, px(36.));
        });
    }

    #[gpui_kit::test]
    fn menu_trigger_is_labeled_and_selects_tabs(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let events = Rc::new(RefCell::new(Vec::new()));
        let host_events = events.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let events = host_events.clone();
            Root::new(
                cx.new(move |_| TabsHost { events }),
                window,
                cx,
            )
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let trigger = window.find_by_label("All tabs");
            assert_eq!(trigger.role(), Some(gpui_kit::Role::Button));
            window.click(tab_menu_id(&ElementId::Name("tabs-host".into())), cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.within("popup-menu").try_find_by_label("Canvas").is_some());
            window.press("down", cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        assert_eq!(events.borrow().as_slice(), [1]);
    }

    struct ClosableHost {
        closed: Rc<RefCell<Vec<usize>>>,
        selections: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for ClosableHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selections = self.selections.clone();
            let close = |index: usize| {
                let closed = self.closed.clone();
                move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {
                    closed.borrow_mut().push(index)
                }
            };
            div().size_full().p(px(8.)).child(
                Tabs::new("tabs-closable")
                    .selected_index(Some(0))
                    .item(TabItem::new("First").closable("close-first", "Close first", close(0)))
                    .item(TabItem::new("Second").closable("close-second", "Close second", close(1)))
                    .item(
                        TabItem::new("Second")
                            .modified(true)
                            .closable("close-third", "Close third", close(2)),
                    )
                    .on_select(move |index, _, _| selections.borrow_mut().push(index)),
            )
        }
    }

    #[gpui_kit::test]
    fn close_buttons_close_without_selecting_and_keep_a_reserved_slot(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let closed = Rc::new(RefCell::new(Vec::new()));
        let selections = Rc::new(RefCell::new(Vec::new()));
        let (host_closed, host_selections) = (closed.clone(), selections.clone());
        let (_, window) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| ClosableHost {
                closed: host_closed,
                selections: host_selections,
            });
            Root::new(host, window, cx)
        });
        let gap = theme().style.layout.workspace_tab_strip_gap;
        window.update(|window, cx| {
            window.render_frame(cx);
            let [first, second, third] = [0usize, 1, 2].map(|index| window.find(index).bounds());
            assert_eq!(second.left() - first.right(), gap);
            assert_eq!(third.left() - second.right(), gap);
            assert_eq!(second.size.width, third.size.width);
            assert!(window.find("close-first").visible());
            assert!(!window.find("close-second").visible());
            assert!(!window.find("close-third").visible());
        });
        for (index, id) in [(1usize, "close-second"), (2, "close-third")] {
            window.update(|window, cx| {
                window.hover(index, cx);
                window.render_frame(cx);
                assert!(window.find(id).visible());
                window.click(id, cx);
            });
        }
        window.run_until_parked();
        assert_eq!(closed.borrow().as_slice(), [1, 2]);
        assert!(selections.borrow().is_empty());
    }

    struct ReorderHost {
        moves: Rc<RefCell<Vec<(usize, usize)>>>,
        selections: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for ReorderHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let moves = self.moves.clone();
            let selections = self.selections.clone();
            div().size_full().p(px(8.)).child(
                Tabs::new("tabs-reorder")
                    .selected_index(Some(0))
                    .item(TabItem::new("First"))
                    .item(TabItem::new("Second"))
                    .item(TabItem::new("Third"))
                    .on_select(move |index, _, _| selections.borrow_mut().push(index))
                    .on_reorder(move |from, to, _, _| moves.borrow_mut().push((from, to))),
            )
        }
    }

    #[gpui_kit::test]
    fn dragging_a_tab_reports_the_move_without_selecting_it(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let moves = Rc::new(RefCell::new(Vec::new()));
        let selections = Rc::new(RefCell::new(Vec::new()));
        let (host_moves, host_selections) = (moves.clone(), selections.clone());
        let (_, window) = cx.add_window_view(move |_, _| ReorderHost {
            moves: host_moves,
            selections: host_selections,
        });
        window.update(|window, cx| {
            window.drag_to(0usize, 2usize, cx);
        });
        window.run_until_parked();
        assert_eq!(moves.borrow().as_slice(), [(0, 2)]);
        assert!(selections.borrow().is_empty());
    }

    struct ContextMenuHost {
        indexes: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for ContextMenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let indexes = self.indexes.clone();
            div().size_full().p(px(8.)).child(
                Tabs::new("tabs-context")
                    .selected_index(Some(0))
                    .item(TabItem::new("First"))
                    .item(TabItem::new("Second"))
                    .context_menu(move |index, menu, _, _| {
                        let indexes = indexes.clone();
                        menu.item(
                            gpui_kit::component::menu::PopupMenuItem::new("Close")
                                .on_click(move |_, _, _| indexes.borrow_mut().push(index)),
                        )
                    }),
            )
        }
    }

    #[gpui_kit::test]
    fn context_menu_callback_receives_the_tab_index(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let indexes = Rc::new(RefCell::new(Vec::new()));
        let host_indexes = indexes.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let indexes = host_indexes.clone();
            Root::new(
                cx.new(move |_| ContextMenuHost { indexes }),
                window,
                cx,
            )
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.right_click(1usize, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        assert_eq!(indexes.borrow().as_slice(), [1]);
    }

    #[test]
    fn default_variant_is_solid_and_underlined_label_roles_use_button_typography() {
        assert_eq!(TabsVariant::default(), TabsVariant::Solid);
        let theme = theme();
        let metrics = theme
            .style
            .typography(tab_label_role(), theme.style.default_size);
        assert_eq!(metrics.size, px(14.));
        assert_eq!(metrics.line_height, px(20.));
    }

    #[test]
    fn underline_tabs_have_no_pressed_plate_and_selected_solid_tabs_keep_their_fill() {
        let theme = theme();
        assert_eq!(
            tab_pressed_background(&theme, TabsVariant::Underline, false),
            None
        );
        assert_eq!(
            tab_pressed_background(&theme, TabsVariant::Underline, true),
            None
        );
        assert_eq!(
            tab_pressed_background(&theme, TabsVariant::Solid, false),
            Some(theme.colors.state.pressed)
        );
        assert_eq!(
            tab_pressed_background(&theme, TabsVariant::Solid, true),
            Some(theme.state_layer(theme.colors.surface.raised, Interaction::Pressed))
        );
    }

    #[test]
    fn visible_tab_range_follows_the_selected_tab() {
        let widths = [px(155.), px(137.), px(100.)];
        assert_eq!(
            visible_tab_range(&widths, px(260.), px(0.), Some(0)),
            0..1
        );
        assert_eq!(
            visible_tab_range(&widths, px(260.), px(0.), Some(1)),
            1..3
        );
        assert_eq!(
            visible_tab_range(&widths, px(260.), px(0.), Some(2)),
            1..3
        );
        assert_eq!(
            visible_tab_range(&widths, px(260.), px(0.), None),
            0..1
        );
        assert_eq!(
            visible_tab_range(&widths, px(120.), px(0.), Some(0)),
            0..1
        );
        let widths = [px(100.), px(100.), px(100.)];
        assert_eq!(
            visible_tab_range(&widths, px(250.), px(0.), Some(0)),
            0..2
        );
        assert_eq!(
            visible_tab_range(&widths, px(250.), px(0.), Some(1)),
            0..2
        );
        assert_eq!(
            visible_tab_range(&widths, px(250.), px(0.), Some(2)),
            1..3
        );
        assert_eq!(
            visible_tab_range(&widths, px(0.), px(0.), Some(2)),
            0..0
        );
        assert_eq!(
            visible_tab_range(&widths, px(-8.), px(0.), Some(2)),
            0..0
        );
    }

    #[test]
    fn tab_menu_id_is_derived_from_the_tabs_id() {
        let id = ElementId::Name("tabs".into());
        assert_eq!(
            tab_menu_id(&id),
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "menu".into())
        );
        assert_ne!(tab_menu_id(&id), id);
    }

    struct OverflowHost;

    impl Render for OverflowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(260.))
                    .items_stretch()
                    .child(
                        Tabs::new("tabs-overflow")
                            .selected_index(Some(0))
                            .menu(true)
                            .menu_label("All tabs")
                            .item(TabItem::new("Files"))
                            .item(TabItem::new("Outline"))
                            .item(TabItem::new("Assets"))
                            .item(TabItem::new("Skills"))
                            .item(TabItem::new("Templates"))
                            .item(TabItem::new("Library")),
                    ),
            )
        }
    }

    struct ActiveOverflowHost {
        selected: usize,
    }

    impl Render for ActiveOverflowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(260.))
                    .items_stretch()
                    .child(
                        Tabs::new("tabs-overflow-active")
                            .selected_index(Some(self.selected))
                            .menu(true)
                            .menu_label("All tabs")
                            .item(TabItem::new("Files"))
                            .item(TabItem::new("Outline"))
                            .item(TabItem::new("Assets"))
                            .item(TabItem::new("Skills"))
                            .item(TabItem::new("Templates"))
                            .item(TabItem::new("Library")),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn overflowing_tabs_never_render_partially_and_move_to_the_menu(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(gpui::size(px(800.), px(600.)));
            Root::new(cx.new(|_| OverflowHost), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let menu_left = window.find_by_label("All tabs").bounds().origin.x;
            let mut visible = 0;
            for index in 0..6 {
                if let Some(tab) = window.try_find(index) {
                    let bounds = tab.bounds();
                    assert!(
                        bounds.right() <= menu_left,
                        "tab {index} is partially clipped: {bounds:?} ends after {menu_left:?}"
                    );
                    visible += 1;
                }
            }
            assert!(visible > 0);
            assert!(visible < 6);
            assert!(window.try_find_by_label("Library").is_none());
            window.click(tab_menu_id(&ElementId::Name("tabs-overflow".into())), cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.within("popup-menu").try_find_by_label("Library").is_some());
        });
    }

    #[gpui_kit::test]
    fn overflowing_tabs_keep_the_selected_tab_visible(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(gpui::size(px(800.), px(600.)));
            Root::new(cx.new(|_| ActiveOverflowHost { selected: 5 }), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let menu_left = window.find_by_label("All tabs").bounds().origin.x;
            let selected = window.find_by_label("Library");
            assert_eq!(selected.role(), Some(gpui_kit::Role::Tab));
            assert!(
                selected.bounds().right() <= menu_left,
                "selected tab is clipped: {:?} ends after {menu_left:?}",
                selected.bounds()
            );
            assert!(window.try_find_by_label("Files").is_none());
        });
    }

    struct SuffixFitHost;

    impl Render for SuffixFitHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(180.))
                    .items_stretch()
                    .child(
                        Tabs::new("tabs-suffix-fit")
                            .selected_index(Some(0))
                            .menu(true)
                            .menu_label("All tabs")
                            .max_width(px(200.))
                            .item(
                                TabItem::new("Account Settings & Preferences").suffix(
                                    div()
                                        .id("active-tab-suffix")
                                        .test_support()
                                        .w(px(20.))
                                        .h(px(16.)),
                                ),
                            ),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn selected_tab_elides_its_label_before_its_suffix(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(gpui::size(px(800.), px(600.)));
            Root::new(cx.new(|_| SuffixFitHost), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let menu_left = window.find_by_label("All tabs").bounds().origin.x;
            let tab = window.try_find(0usize).expect("selected tab is visible");
            let suffix = window.find("active-tab-suffix");
            assert!(tab.bounds().right() <= menu_left);
            assert!(suffix.bounds().right() <= tab.bounds().right());
            assert_eq!(suffix.bounds().size.width, px(20.));
        });
    }

    struct SuffixOverflowHost;

    impl Render for SuffixOverflowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(210.))
                    .items_stretch()
                    .child(
                        Tabs::new("tabs-suffix-overflow")
                            .selected_index(Some(1))
                            .menu(true)
                            .menu_label("All tabs")
                            .item(
                                TabItem::new("One").suffix(
                                    div()
                                        .id("suffix-one")
                                        .test_support()
                                        .w(px(20.))
                                        .h(px(16.)),
                                ),
                            )
                            .item(
                                TabItem::new("Two").suffix(
                                    div()
                                        .id("suffix-two")
                                        .test_support()
                                        .w(px(20.))
                                        .h(px(16.)),
                                ),
                            ),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn suffixed_tabs_use_their_measured_width_once(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(gpui::size(px(800.), px(600.)));
            Root::new(cx.new(|_| SuffixOverflowHost), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let menu_left = window.find_by_label("All tabs").bounds().origin.x;
            let first = window
                .try_find_by_label("One")
                .expect("first suffixed tab fits");
            let selected = window
                .try_find_by_label("Two")
                .expect("selected suffixed tab is visible");
            assert!(first.bounds().right() <= menu_left);
            assert!(selected.bounds().right() <= menu_left);
            assert_eq!(window.find("suffix-one").bounds().size.width, px(20.));
            assert_eq!(window.find("suffix-two").bounds().size.width, px(20.));
        });
    }

    struct OverflowIndexHost {
        selections: Rc<RefCell<Vec<usize>>>,
        menus: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for OverflowIndexHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selections = self.selections.clone();
            let menus = self.menus.clone();
            div().size_full().child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(230.))
                    .items_stretch()
                    .child(
                        Tabs::new("tabs-overflow-index")
                            .selected_index(Some(5))
                            .menu(true)
                            .menu_label("All tabs")
                            .on_select(move |index, _, _| selections.borrow_mut().push(index))
                            .context_menu(move |index, menu, _, _| {
                                let menus = menus.clone();
                                menu.item(
                                    gpui_kit::component::menu::PopupMenuItem::new("Close")
                                        .on_click(move |_, _, _| menus.borrow_mut().push(index)),
                                )
                            })
                            .item(TabItem::new("Tab 0").suffix(div().w(px(28.)).h(px(16.))))
                            .item(TabItem::new("Tab 1").suffix(div().w(px(28.)).h(px(16.))))
                            .item(TabItem::new("Tab 2").suffix(div().w(px(28.)).h(px(16.))))
                            .item(TabItem::new("Tab 3").suffix(div().w(px(28.)).h(px(16.))))
                            .item(TabItem::new("Tab 4").suffix(div().w(px(28.)).h(px(16.))))
                            .item(TabItem::new("Tab 5").suffix(div().w(px(28.)).h(px(16.)))),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn overflowed_tabs_keep_original_indices_for_selection_and_context_menu(
        cx: &mut TestAppContext,
    ) {
        cx.update(install_theme);
        let selections = Rc::new(RefCell::new(Vec::new()));
        let menus = Rc::new(RefCell::new(Vec::new()));
        let host_selections = selections.clone();
        let host_menus = menus.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let selections = host_selections.clone();
            let menus = host_menus.clone();
            Root::new(
                cx.new(move |_| OverflowIndexHost { selections, menus }),
                window,
                cx,
            )
        });
        let first_visible_index = window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find_by_label("All tabs").is_some());
            let first = window.find(0usize);
            let label = first.label().expect("first visible tab has a label");
            let index = label
                .strip_prefix("Tab ")
                .and_then(|suffix| suffix.parse::<usize>().ok())
                .expect("first visible tab label carries its original index");
            assert!(
                index > 0,
                "tabs did not overflow: first visible tab is {label}"
            );
            window.right_click(0usize, cx);
            index
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.click(0usize, cx);
        });
        window.run_until_parked();
        assert_eq!(menus.borrow().as_slice(), [first_visible_index]);
        assert_eq!(selections.borrow().as_slice(), [first_visible_index]);
    }
}
