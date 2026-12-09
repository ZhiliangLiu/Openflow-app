use std::rc::Rc;

use gpui_kit::component::sidebar::{Sidebar, SidebarItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Collapsible, Disableable, Icon, IconName, Selectable, Size, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use crate::design::count_badge::CountBadge;
use crate::design::status::{StatusDot, StatusTone};
use crate::motion::{MotionChannel, MotionDuration, MotionEasing};

use super::row::{Row, navigation_profile, styled_text};

type NavClick = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct AppSidebar {
    id: ElementId,
    collapsed: bool,
    header: Option<AnyElement>,
    footer: Option<AnyElement>,
    sections: Vec<NavSection>,
    region_focused: bool,
}

impl AppSidebar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            collapsed: false,
            header: None,
            footer: None,
            sections: Vec::new(),
            region_focused: false,
        }
    }

    pub fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    pub fn header(mut self, element: impl IntoElement) -> Self {
        self.header = Some(element.into_any_element());
        self
    }

    pub fn footer(mut self, element: impl IntoElement) -> Self {
        self.footer = Some(element.into_any_element());
        self
    }

    pub fn section(mut self, section: NavSection) -> Self {
        self.sections.push(section);
        self
    }

    pub fn region_focused(mut self, focused: bool) -> Self {
        self.region_focused = focused;
        self
    }
}

#[derive(Clone)]
pub struct NavSection {
    id: ElementId,
    title: Option<SharedString>,
    items: Vec<NavItem>,
    hide_when_collapsed: bool,
    collapsed: bool,
}

impl NavSection {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            items: Vec::new(),
            hide_when_collapsed: false,
            collapsed: false,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn item(mut self, item: NavItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn hide_when_collapsed(mut self, hide: bool) -> Self {
        self.hide_when_collapsed = hide;
        self
    }

    fn is_visible(&self, collapsed: bool) -> bool {
        !(collapsed && self.hide_when_collapsed)
    }

    fn render_with(
        self,
        id: impl Into<ElementId>,
        collapsed: bool,
        region_focused: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let id = id.into();
        if !self.is_visible(collapsed) {
            return v_flex().id(id).into_any_element();
        }
        let mut focus_targets: Vec<(FocusHandle, bool)> = Vec::new();
        let mut rows = Vec::new();
        for item in self.items {
            let handle = window
                .use_keyed_state(
                    ElementId::Name(format!("{id}-{}-focus", item.id).into()),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            let navigable = !item.disabled && item.on_click.is_some();
            if navigable {
                focus_targets.push((handle.clone(), true));
            }
            rows.push(item.render_nav(handle, collapsed, region_focused, window, cx));
        }
        let title = self.title;
        let mut section = v_flex()
            .id(id)
            .role(Role::Group)
            .gap(theme.style.space.control_gap)
            .when_some(title.clone(), |section, title| section.aria_label(title))
            .when(!collapsed, |section| {
                section.when_some(title, |section, title| {
                    section.child(
                        styled_text(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.muted)
                            .px(theme.style.size_metrics(Size::Medium).button_padding_x)
                            .child(title),
                    )
                })
            })
            .on_key_down(move |event, window, cx| {
                if !matches!(event.keystroke.key.as_str(), "up" | "down") {
                    return;
                }
                let current = focus_targets
                    .iter()
                    .position(|(handle, _)| handle.is_focused(window));
                let Some(current) = current else {
                    return;
                };
                let step: isize = if event.keystroke.key == "up" { -1 } else { 1 };
                let count = focus_targets.len();
                let next = (1..=count)
                    .map(|offset| {
                        (current as isize + step * offset as isize).rem_euclid(count as isize)
                            as usize
                    })
                    .find(|index| focus_targets[*index].1);
                if let Some(next) = next {
                    focus_targets[next].0.focus(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        section = section.children(rows);
        section.into_any_element()
    }
}

impl Collapsible for NavSection {
    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    fn is_collapsed(&self) -> bool {
        self.collapsed
    }
}

impl SidebarItem for NavSection {
    fn render(
        self,
        _: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let collapsed = self.collapsed;
        let id = self.id.clone();
        self.render_with(id, collapsed, false, window, cx)
    }
}

#[derive(Clone)]
struct SidebarEntry {
    section: NavSection,
    collapsed: bool,
    region_focused: bool,
}

impl Collapsible for SidebarEntry {
    fn collapsed(self, _: bool) -> Self {
        self
    }

    fn is_collapsed(&self) -> bool {
        self.collapsed
    }
}

impl SidebarItem for SidebarEntry {
    fn render(
        self,
        _: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let collapsed = self.collapsed;
        let region_focused = self.region_focused;
        let id = self.section.id.clone();
        self.section
            .render_with(id, collapsed, region_focused, window, cx)
    }
}

#[derive(Clone, IntoElement)]
pub struct NavItem {
    id: ElementId,
    icon: IconName,
    label: SharedString,
    count: Option<usize>,
    status: Option<StatusTone>,
    on_click: Option<Rc<NavClick>>,
    selected: bool,
    disabled: bool,
}

impl NavItem {
    pub fn new(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            count: None,
            status: None,
            on_click: None,
            selected: false,
            disabled: false,
        }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn status(mut self, tone: StatusTone) -> Self {
        self.status = Some(tone);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    fn render_nav(
        self,
        handle: FocusHandle,
        rail: bool,
        region_focused: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let label = self.label.clone();
        let count = self.count;
        let on_click = self.on_click;
        let leading = match self.status {
            Some(tone) => StatusDot::new(tone).into_any_element(),
            None => Icon::new(self.icon)
                .with_size(Size::Medium)
                .into_any_element(),
        };
        let leading = if rail {
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(leading)
                .into_any_element()
        } else {
            leading
        };
        let row = Row::new(self.id.clone())
            .selected(self.selected)
            .disabled(self.disabled)
            .region_focused(region_focused)
            .focus_handle(&handle)
            .label(label.clone())
            .when(rail, |row| row.hide_label())
            .leading(leading)
            .when(!rail, |row| {
                row.when_some(count, |row, count| row.trailing(CountBadge::new(count)))
            })
            .when_some(on_click, |row, handler| {
                row.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx))
            });
        let rendered = row.render_profile(navigation_profile(&theme, rail), window, cx);
        if rail {
            div()
                .id(ElementId::Name(format!("{}-rail", self.id).into()))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .child(rendered)
                .into_any_element()
        } else {
            rendered
        }
    }
}

impl Selectable for NavItem {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Disableable for NavItem {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(
                ElementId::Name(format!("{}-focus", self.id).into()),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        self.render_nav(handle, false, false, window, cx)
    }
}

fn sidebar_width(theme: &AppTheme, collapsed: bool) -> Pixels {
    match collapsed {
        true => theme.style.layout.rail_width,
        false => theme.style.layout.sidebar_width,
    }
}

impl RenderOnce for AppSidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let target = sidebar_width(&theme, self.collapsed);
        let animated = crate::motion::transition(
            (self.id.clone(), SharedString::from("sidebar-width")),
            target.as_f32(),
            MotionDuration::Slow,
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        );
        let collapsed = self.collapsed;
        let region_focused = self.region_focused;
        let entries = self
            .sections
            .into_iter()
            .map(|section| SidebarEntry {
                section,
                collapsed,
                region_focused,
            })
            .collect::<Vec<_>>();
        let sidebar = Sidebar::new(self.id.clone())
            .collapsible(false)
            .w(target)
            .when_some(self.header, |sidebar, header| sidebar.header(header))
            .when_some(self.footer, |sidebar, footer| sidebar.footer(footer))
            .children(entries);
        div()
            .id(ElementId::Name(format!("{}-clip", self.id).into()))
            .h_full()
            .overflow_hidden()
            .w(px(animated))
            .child(sidebar)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppSidebar, NavItem, NavSection, sidebar_width};
    use gpui_kit::component::{IconName, Selectable as _};
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    #[test]
    fn collapsed_sections_preserve_visible_nav_ids() {
        let recent = NavSection::new("recent")
            .item(NavItem::new("recent-project", IconName::Folder, "Recent"))
            .hide_when_collapsed(true);
        assert!(!recent.is_visible(true));
        assert!(recent.is_visible(false));
        let projects = NavSection::new("projects").item(NavItem::new(
            "projects",
            IconName::Folder,
            "Projects",
        ));
        assert!(projects.is_visible(true));
        assert!(projects.is_visible(false));
    }

    #[test]
    fn sidebar_mode_width_comes_from_tokens() {
        let theme = theme();
        assert_eq!(sidebar_width(&theme, true), theme.style.layout.rail_width);
        assert_eq!(
            sidebar_width(&theme, false),
            theme.style.layout.sidebar_width
        );
    }

    #[test]
    fn nav_item_selection_is_controlled() {
        let item = NavItem::new("settings", IconName::Settings, "Settings");
        assert!(!item.selected);
        assert!(item.selected(true).is_selected());
        let _ = AppSidebar::new("sidebar").section(NavSection::new("main").item(NavItem::new(
            "home",
            IconName::Folder,
            "Home",
        )));
    }
}
