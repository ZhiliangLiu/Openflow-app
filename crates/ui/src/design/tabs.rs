use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar, TabVariant as KitTabVariant};
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept};
use super::{button_state, projected_kit_size, scaled, typography};

type TabClick = dyn Fn(&ClickEvent, &mut Window, &mut App);
type TabSelect = dyn Fn(usize, &mut Window, &mut App);
type TabContextMenu = dyn Fn(usize, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsVariant {
    #[default]
    Solid,
    Underline,
}

pub struct TabItem {
    label: SharedString,
    icon: Option<Icon>,
    suffix: Option<AnyElement>,
    disabled: bool,
    on_click: Option<Rc<TabClick>>,
}

impl TabItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            suffix: None,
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
    on_select: Option<Rc<TabSelect>>,
    context_menu: Option<Rc<TabContextMenu>>,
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
            on_select: None,
            context_menu: None,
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
}

fn tab_menu_id(id: &ElementId) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), "menu".into())
}

fn tab_label_role() -> TypographyRole {
    TypographyRole::Button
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

struct MenuTab {
    label: SharedString,
    icon: Option<Icon>,
    disabled: bool,
    on_click: Option<Rc<TabClick>>,
}

impl RenderOnce for Tabs {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let style = self.style;
        let metrics = theme.style.size_metrics(size);
        let select = self.on_select.clone();
        let selected_index = self.selected_index;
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
        let item_tabs = self
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let TabItem {
                    label,
                    icon,
                    suffix,
                    disabled,
                    on_click,
                } = item;
                let mut content = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .min_w_0();
                if let Some(icon) = icon {
                    content = content.child(
                        icon.with_size(Size::Size(scaled(metrics.icon, cx)))
                            .flex_shrink_0(),
                    );
                }
                content = content.child(
                    typography(
                        div().min_w_0().truncate(),
                        tab_label_role(),
                        size,
                        cx,
                    )
                    .child(label.clone()),
                );
                let mut tab = Tab::new()
                    .aria_label(label)
                    .disabled(disabled)
                    .child(content)
                    .when_some(suffix, |tab, suffix| tab.suffix(suffix));
                if disabled {
                    tab = tab.opacity(theme.style.disabled_opacity());
                } else {
                    tab = tab
                        .cursor_default()
                        .active(|style| style.bg(theme.colors.state.pressed));
                }
                let select_for_tab = select.clone();
                if !disabled && (on_click.is_some() || select_for_tab.is_some()) {
                    tab = tab.on_click(move |event, window, cx| {
                        activate_tab(
                            on_click.as_ref(),
                            select_for_tab.as_ref(),
                            index,
                            event,
                            window,
                            cx,
                        );
                    });
                }
                tab
            })
            .collect::<Vec<_>>();
        let menu_trigger = self.menu.then(|| {
            let label: SharedString = self
                .menu_label
                .unwrap_or_else(|| t!("design.tabs.more").into_owned().into());
            let menu_id = tab_menu_id(&self.id);
            let menu_items = menu_tabs;
            let select = select.clone();
            let small = theme.style.size_metrics(Size::Small);
            let height = scaled(small.button_height, cx);
            button_state(Button::new(menu_id), true, false, cx)
                .with_size(projected_kit_size(small))
                .size(height)
                .ghost()
                .icon(concept(Concept::More))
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
        let variant = match self.variant {
            TabsVariant::Solid => KitTabVariant::Tab,
            TabsVariant::Underline => KitTabVariant::Underline,
        };
        let bar = TabBar::new(self.id.clone())
            .with_variant(variant)
            .with_size(size)
            .flex_shrink_0()
            .when(self.variant == TabsVariant::Solid, |bar| {
                bar.bg(theme.colors.surface.panel)
            })
            .when_some(self.prefix, |bar, prefix| bar.prefix(prefix))
            .when_some(suffix, |bar, suffix| bar.suffix(suffix))
            .when_some(self.max_width, |bar, width| bar.max_width(width))
            .when_some(self.context_menu, |bar, build| {
                bar.context_menu(move |index, menu, window, cx| {
                    (build.as_ref())(index, menu, window, cx)
                })
            })
            .selected_index(selected_index.unwrap_or(usize::MAX))
            .children(item_tabs)
            .refine_style(&style);
        bar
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
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{TabItem, Tabs, TabsVariant, tab_label_role, tab_menu_id};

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
    fn tab_menu_id_is_derived_from_the_tabs_id() {
        let id = ElementId::Name("tabs".into());
        assert_eq!(
            tab_menu_id(&id),
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "menu".into())
        );
        assert_ne!(tab_menu_id(&id), id);
    }
}
