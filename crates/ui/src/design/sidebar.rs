use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::sidebar::{Sidebar, SidebarItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Collapsible, Disableable, Icon, Selectable, Sizable, Size, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div, px,
};
use theme::{AppTheme, Interaction, TypographyRole};

use crate::design::count_badge::CountBadge;
use crate::design::status::{StatusDot, StatusTone};
use crate::motion::{MotionChannel, MotionDuration, MotionEasing, MotionSpring};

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
        top_gap: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let id = id.into();
        if !self.is_visible(collapsed) {
            return v_flex().id(id).into_any_element();
        }
        let profile = navigation_profile(&theme, collapsed, true);
        let selected = self
            .items
            .iter()
            .position(|item| item.selected && !item.disabled);
        let indicator_id = ElementId::from((id.clone(), "nav-indicator"));
        let position = window.use_keyed_state(
            (indicator_id.clone(), SharedString::from("position")),
            cx,
            |_, _| Cell::new(Pixels::ZERO),
        );
        let active = window.is_window_active();
        let offset = if let Some(index) = selected {
            let target = (profile.height + theme.style.space.control_gap) * index as f32;
            if active && !cx.reduce_motion() {
                px(crate::motion::spring(
                    (indicator_id.clone(), SharedString::from("slide")),
                    target.as_f32(),
                    MotionSpring::Move,
                    window,
                    cx,
                ))
            } else {
                target
            }
        } else {
            position.read(cx).get()
        };
        let opacity = crate::motion::transition(
            (indicator_id.clone(), SharedString::from("opacity")),
            if selected.is_some() { 1. } else { 0. },
            if active {
                MotionDuration::Fast
            } else {
                MotionDuration::Instant
            },
            if selected.is_some() {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
            MotionChannel::Opacity,
            window,
            cx,
        );
        let indicator = (opacity > 0.).then(|| {
            div()
                .id(indicator_id)
                .test_support()
                .absolute()
                .left_0()
                .right_0()
                .top(offset)
                .h(profile.height)
                .rounded(profile.radius)
                .bg(theme.state_layer(theme.colors.surface.panel, Interaction::Selected))
                .opacity(opacity)
                .on_prepaint(move |_, _, cx| position.read(cx).set(offset))
        });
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
            rows.push(item.render_nav(handle, collapsed, region_focused, true, window, cx));
        }
        let title = self.title;
        let title_id = ElementId::from((id.clone(), "title"));
        let metrics = theme.style.size_metrics(Size::Medium);
        v_flex()
            .id(id)
            .role(Role::Group)
            .gap(theme.style.space.control_gap)
            .pt(top_gap)
            .when_some(title.clone(), |section, title| section.aria_label(title))
            .when(!collapsed, |section| {
                section.when_some(title, |section, title| {
                    section.child(
                        styled_text(
                            div().id(title_id).test_support(),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .ml(profile.label_inset() - metrics.icon - metrics.gap)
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
            })
            .child(
                v_flex()
                    .relative()
                    .gap(theme.style.space.control_gap)
                    .children(indicator)
                    .children(rows),
            )
            .into_any_element()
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
        self.render_with(id, collapsed, false, Pixels::ZERO, window, cx)
    }
}

#[derive(Clone)]
struct SidebarEntry {
    section: NavSection,
    collapsed: bool,
    region_focused: bool,
    top_gap: Pixels,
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
            .render_with(id, collapsed, region_focused, self.top_gap, window, cx)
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
        section_indicator: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let label = self.label.clone();
        let count = self.count.filter(|_| self.status.is_none());
        let on_click = self.on_click;
        let leading = match self.status {
            Some(tone) => StatusDot::new(tone).into_any_element(),
            None => Icon::new(self.icon)
                .with_size(Size::Medium)
                .into_any_element(),
        };
        let row = Row::new(self.id.clone())
            .selected(self.selected)
            .disabled(self.disabled)
            .region_focused(region_focused)
            .focus_handle(&handle)
            .label(label.clone())
            .when(rail, |row| row.hide_label());
        let row = if rail {
            row.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(leading),
            )
        } else {
            row.leading(leading)
                .when_some(count, |row, count| row.trailing(CountBadge::new(count)))
        };
        let row = row.when_some(on_click, |row, handler| {
            row.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx))
        });
        let rendered = row.render_profile(
            navigation_profile(&theme, rail, section_indicator),
            window,
            cx,
        );
        if rail {
            div()
                .id(ElementId::Name(format!("{}-rail", self.id).into()))
                .w_full()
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
        self.render_nav(handle, false, false, false, window, cx)
    }
}

fn sidebar_width(theme: &AppTheme, collapsed: bool) -> Pixels {
    if collapsed {
        theme.style.layout.rail_width
    } else {
        theme.style.layout.sidebar_width
    }
}

impl RenderOnce for AppSidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let target = sidebar_width(&theme, self.collapsed);
        let animated = crate::motion::transition(
            (self.id.clone(), SharedString::from("sidebar-width")),
            target.as_f32(),
            if window.is_window_active() {
                MotionDuration::Slow
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        );
        let collapsed = self.collapsed;
        let region_focused = self.region_focused;
        let section_gap = theme.style.space.section_gap;
        let mut has_visible_section = false;
        let entries = self
            .sections
            .into_iter()
            .map(|section| {
                let is_visible = section.is_visible(collapsed);
                let is_titled = section.title.is_some();
                let renders_section = is_visible && (is_titled || !section.items.is_empty());
                let top_gap = if renders_section && has_visible_section && !collapsed && is_titled {
                    section_gap
                } else {
                    Pixels::ZERO
                };
                if renders_section {
                    has_visible_section = true;
                }
                SidebarEntry {
                    section,
                    collapsed,
                    region_focused,
                    top_gap,
                }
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
            .flex_shrink_0()
            .overflow_hidden()
            .w(px(animated))
            .child(sidebar)
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use gpui_kit::assets::IconName;
    use gpui_kit::base::{ReduceMotionPreference, h_flex, set_reduce_motion_preference};
    use gpui_kit::component::Selectable as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, ElementId, IntoElement, ParentElement as _, Pixels, Render, Role,
        Styled as _, TestAppContext, Window,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{AppSidebar, NavItem, NavSection, sidebar_width};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn caption_id(section: &'static str) -> ElementId {
        ElementId::from((ElementId::from(section), "title"))
    }

    fn label_id(item: &'static str) -> ElementId {
        ElementId::from((ElementId::from(item), "label"))
    }

    struct SidebarHost {
        selected: &'static str,
        collapsed: bool,
    }

    impl Render for SidebarHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            AppSidebar::new("sidebar")
                .collapsed(self.collapsed)
                .region_focused(false)
                .section(
                    NavSection::new("main")
                        .item(
                            NavItem::new("home", IconName::House, "Home")
                                .selected(self.selected == "home")
                                .on_click(|_, _, _| {}),
                        )
                        .item(
                            NavItem::new("projects", IconName::Folder, "Projects")
                                .selected(self.selected == "projects"),
                        ),
                )
                .section(
                    NavSection::new("recent")
                        .title("Recent")
                        .item(NavItem::new("recent-a", IconName::Folder, "Night Courier"))
                        .item(NavItem::new("recent-b", IconName::Folder, "Paper Lantern"))
                        .hide_when_collapsed(true),
                )
                .section(
                    NavSection::new("other")
                        .item(NavItem::new("about", IconName::Settings, "About"))
                        .item(
                            NavItem::new("settings", IconName::Settings, "Settings")
                                .selected(self.selected == "settings"),
                        ),
                )
        }
    }

    struct FirstSectionHost;

    impl Render for FirstSectionHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .size_full()
                .items_start()
                .child(
                    AppSidebar::new("untitled-sidebar")
                        .collapsed(false)
                        .section(NavSection::new("untitled-section").item(NavItem::new(
                            "untitled-home",
                            IconName::House,
                            "Home",
                        ))),
                )
                .child(
                    AppSidebar::new("titled-sidebar")
                        .collapsed(false)
                        .section(NavSection::new("empty-section"))
                        .section(
                            NavSection::new("titled-section")
                                .title("Main")
                                .item(NavItem::new("titled-home", IconName::House, "Home")),
                        ),
                )
                .child(
                    AppSidebar::new("title-only-sidebar")
                        .collapsed(false)
                        .section(NavSection::new("title-only-section").title("Sections")),
                )
        }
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
    }

    #[gpui_kit::test]
    fn titled_groups_use_section_gap_while_untitled_groups_stay_tight(cx: &mut TestAppContext) {
        let app_theme = theme();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(app_theme.clone(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let projects = window.update(|window, _| window.find("projects").bounds());
        let caption = window.update(|window, _| window.find(caption_id("recent")).bounds());
        let first_recent = window.update(|window, _| window.find("recent-a").bounds());
        let last_recent = window.update(|window, _| window.find("recent-b").bounds());
        let about = window.update(|window, _| window.find("about").bounds());
        assert_eq!(
            caption.origin.y - projects.bottom(),
            app_theme.style.space.section_gap
        );
        assert_eq!(
            first_recent.origin.y - caption.bottom(),
            app_theme.style.space.control_gap
        );
        assert_eq!(about.origin.y - last_recent.bottom(), Pixels::ZERO);
    }

    #[gpui_kit::test]
    fn group_caption_shares_the_row_icon_column(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let caption = window.update(|window, _| window.find(caption_id("recent")).bounds());
        let home_label = window.update(|window, _| window.find(label_id("home")).bounds());
        let recent_label = window.update(|window, _| window.find(label_id("recent-a")).bounds());
        let app_theme = theme();
        let metrics = app_theme
            .style
            .size_metrics(gpui_kit::component::Size::Medium);
        let label_offset = metrics.icon + metrics.gap;
        assert_eq!(caption.origin.x + label_offset, home_label.origin.x);
        assert_eq!(home_label.origin.x, recent_label.origin.x);
    }

    #[gpui_kit::test]
    fn first_titled_section_adds_no_gap_before_its_caption(cx: &mut TestAppContext) {
        let app_theme = theme();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(app_theme.clone(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| FirstSectionHost);
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let untitled_row = window.update(|window, _| window.find("untitled-home").bounds());
        let caption = window.update(|window, _| window.find(caption_id("titled-section")).bounds());
        let titled_row = window.update(|window, _| window.find("titled-home").bounds());
        let title_only =
            window.update(|window, _| window.find(caption_id("title-only-section")).bounds());
        assert_eq!(caption.origin.y, untitled_row.origin.y);
        assert_eq!(
            titled_row.origin.y - caption.bottom(),
            app_theme.style.space.control_gap
        );
        assert!(title_only.size.height > Pixels::ZERO);
    }

    #[gpui_kit::test]
    fn collapsed_rail_hides_group_captions_without_phantom_gaps(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: true,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        assert!(
            window
                .update(|window, _| window.try_find(caption_id("recent")))
                .is_none()
        );
        assert!(
            window
                .update(|window, _| window.try_find("recent-a"))
                .is_none()
        );
        let projects = window.update(|window, _| window.find("projects").bounds());
        let about = window.update(|window, _| window.find("about").bounds());
        assert_eq!(about.origin.y, projects.bottom());
        let row = window.update(|window, _| window.find("home"));
        assert_eq!(row.selected(), Some(true));
    }

    #[gpui_kit::test]
    fn rail_rows_keep_their_accessible_label(cx: &mut TestAppContext) {
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: true,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let row = window.update(|window, _| window.find("home"));
        assert_eq!(row.role(), Some(Role::Button));
        assert_eq!(row.label(), Some("Home"));
        assert_eq!(row.selected(), Some(true));
        assert!(row.visible());
    }

    #[gpui_kit::test]
    fn nav_section_indicator_skips_slide_when_entering_from_other_section(cx: &mut TestAppContext) {
        let theme = theme();
        let half_fade = theme.style.motion.fast / 2;
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(theme, cx);
            set_reduce_motion_preference(ReduceMotionPreference::Allow, cx);
        });
        let (sidebar, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: true,
        });
        let main_indicator = ElementId::from((ElementId::from("main"), "nav-indicator"));
        let other_indicator = ElementId::from((ElementId::from("other"), "nav-indicator"));
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        window.update(|window, cx| {
            sidebar.update(cx, |sidebar, cx| {
                sidebar.selected = "projects";
                cx.notify();
            });
            window.render_frame(cx);
            let indicator = window.find(main_indicator).bounds();
            assert_eq!(indicator.origin.y, window.find("home").bounds().origin.y);
            sidebar.update(cx, |sidebar, cx| {
                sidebar.selected = "settings";
                cx.notify();
            });
            window.render_frame(cx);
        });
        window.cx.background_executor.advance_clock(half_fade);
        window.update(|window, cx| {
            window.render_frame(cx);
            let indicator = window.find(other_indicator).bounds();
            assert_eq!(
                indicator.origin.y,
                window.find("settings").bounds().origin.y
            );
        });
    }

    #[gpui_kit::test]
    fn nav_section_indicator_settles_on_the_target_row_within_a_section(cx: &mut TestAppContext) {
        const SETTLE_STEPS: usize = 6;
        let theme = theme();
        let settle_step = theme.style.motion.slow;
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(theme, cx);
            set_reduce_motion_preference(ReduceMotionPreference::Allow, cx);
        });
        let (sidebar, window) = cx.add_window_view(|_, _| SidebarHost {
            selected: "home",
            collapsed: true,
        });
        let main_indicator = ElementId::from((ElementId::from("main"), "nav-indicator"));
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        window.update(|window, cx| {
            sidebar.update(cx, |sidebar, cx| {
                sidebar.selected = "projects";
                cx.notify();
            });
            window.render_frame(cx);
        });
        for _ in 0..SETTLE_STEPS {
            window.cx.background_executor.advance_clock(settle_step);
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
        }
        window.update(|window, _| {
            assert_eq!(
                window.find(main_indicator).bounds().origin.y,
                window.find("projects").bounds().origin.y
            );
        });
    }
}
