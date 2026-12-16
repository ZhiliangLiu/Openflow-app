use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, Side};
use gpui_kit::{Action, AnyElement, App, ClickEvent, Context, FocusHandle, SharedString, Window};

use super::icons::{self, Concept};

const MAX_MENU_COMMANDS: usize = 12;

type MenuSelect = dyn Fn(&ClickEvent, &mut Window, &mut App);

pub struct AppMenuItem {
    label: SharedString,
    icon: Option<IconName>,
    action: Option<Box<dyn Action>>,
    shortcut: Option<FocusHandle>,
    checked: bool,
    danger: bool,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    render: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>>,
    on_select: Option<Rc<MenuSelect>>,
}

impl AppMenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            action: None,
            shortcut: None,
            checked: false,
            danger: false,
            disabled: false,
            accessibility_label: None,
            render: None,
            on_select: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn concept(mut self, concept: Concept) -> Self {
        self.icon = Some(icons::concept(concept));
        self
    }

    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    pub fn shortcut_from(mut self, focus: FocusHandle) -> Self {
        self.shortcut = Some(focus);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn content(
        mut self,
        render: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.render = Some(Box::new(render));
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    fn into_popup_item(self) -> PopupMenuItem {
        if let Some(render) = self.render {
            let accessibility_label = self
                .accessibility_label
                .unwrap_or_else(|| self.label.clone());
            let mut item = PopupMenuItem::element(move |window, cx| render(window, cx))
                .accessibility_label(accessibility_label);
            if let Some(icon) = self.icon {
                item = item.icon(icon);
            }
            if let Some(action) = self.action {
                item = item.action(action);
            }
            if self.checked {
                item = item.checked(true);
            }
            if self.danger {
                item = item.danger();
            }
            if self.disabled {
                item = item.disabled(true);
            }
            if let Some(handler) = self.on_select {
                item =
                    item.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx));
            }
            return item;
        }
        let mut item = PopupMenuItem::new(self.label);
        if let Some(icon) = self.icon {
            item = item.icon(icon);
        }
        if let Some(action) = self.action {
            item = item.action(action);
        }
        if self.checked {
            item = item.checked(true);
        }
        if self.danger {
            item = item.danger();
        }
        if self.disabled {
            item = item.disabled(true);
        }
        if let Some(handler) = self.on_select {
            item = item.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx));
        }
        item
    }
}

impl Disableable for AppMenuItem {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

enum MenuEntry {
    Item(AppMenuItem),
    Separator,
    Submenu {
        label: SharedString,
        icon: Option<IconName>,
        menu: AppMenu,
    },
}

#[derive(Default)]
pub struct AppMenu {
    entries: Vec<MenuEntry>,
}

impl AppMenu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn item(mut self, item: AppMenuItem) -> Self {
        self.entries.push(MenuEntry::Item(item));
        self
    }

    pub fn separator(mut self) -> Self {
        self.entries.push(MenuEntry::Separator);
        self
    }

    pub fn submenu(mut self, label: impl Into<SharedString>, submenu: AppMenu) -> Self {
        self.entries.push(MenuEntry::Submenu {
            label: label.into(),
            icon: None,
            menu: submenu,
        });
        self
    }

    pub fn submenu_with_concept(
        mut self,
        concept: Concept,
        label: impl Into<SharedString>,
        submenu: AppMenu,
    ) -> Self {
        self.entries.push(MenuEntry::Submenu {
            label: label.into(),
            icon: Some(icons::concept(concept)),
            menu: submenu,
        });
        self
    }

    pub fn build(self, menu: PopupMenu) -> PopupMenu {
        self.debug_assert_shape();
        debug_assert!(
            !self.has_submenu(),
            "AppMenu::build only populates leaf menus; use build_in for a menu with submenus"
        );
        self.apply_leaf(menu)
    }

    pub fn build_in(
        self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        self.debug_assert_shape();
        let entries = self.normalized();
        let context = menu_action_context(&entries);
        let mut menu = menu.check_side(Side::Right);
        for entry in entries {
            match entry {
                MenuEntry::Item(item) => {
                    menu = menu.item(item.into_popup_item());
                }
                MenuEntry::Separator => {
                    menu = menu.separator();
                }
                MenuEntry::Submenu {
                    label,
                    icon,
                    menu: child,
                } => {
                    let child = Rc::new(RefCell::new(Some(child)));
                    let icon = icon.map(|icon| Icon::new(icon));
                    menu = menu.submenu_with_icon(
                        icon,
                        label,
                        window,
                        cx,
                        move |menu, window, cx| {
                            let child = child.borrow_mut().take();
                            match child {
                                Some(child) => child.build_in(menu, window, cx),
                                None => menu,
                            }
                        },
                    );
                }
            }
        }
        if let Some(context) = context {
            menu = menu.action_context(context);
        }
        menu
    }

    fn apply_leaf(self, mut menu: PopupMenu) -> PopupMenu {
        let entries = clean_entries(
            self.entries
                .into_iter()
                .filter(|entry| !matches!(entry, MenuEntry::Submenu { .. }))
                .collect(),
        );
        let context = menu_action_context(&entries);
        menu = menu.check_side(Side::Right);
        for entry in entries {
            match entry {
                MenuEntry::Item(item) => {
                    menu = menu.item(item.into_popup_item());
                }
                MenuEntry::Separator => {
                    menu = menu.separator();
                }
                MenuEntry::Submenu { .. } => {}
            }
        }
        if let Some(context) = context {
            menu = menu.action_context(context);
        }
        menu
    }

    fn normalized(self) -> Vec<MenuEntry> {
        clean_entries(self.entries)
    }

    fn command_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !matches!(entry, MenuEntry::Separator))
            .count()
    }

    fn has_submenu(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry, MenuEntry::Submenu { .. }))
    }

    fn debug_assert_shape(&self) {
        debug_assert!(
            self.command_count() <= MAX_MENU_COMMANDS,
            "a popup menu shows at most {MAX_MENU_COMMANDS} commands, separators excluded"
        );
        for entry in &self.entries {
            if let MenuEntry::Submenu { menu, .. } = entry {
                menu.debug_assert_shape();
            }
        }
    }
}

fn clean_entries(entries: Vec<MenuEntry>) -> Vec<MenuEntry> {
    let mut cleaned = Vec::new();
    for entry in entries {
        match entry {
            MenuEntry::Separator
                if cleaned.is_empty()
                    || cleaned
                        .last()
                        .is_some_and(|entry| matches!(entry, MenuEntry::Separator)) => {}
            entry => cleaned.push(entry),
        }
    }
    if cleaned
        .last()
        .is_some_and(|entry| matches!(entry, MenuEntry::Separator))
    {
        cleaned.pop();
    }
    cleaned
}

fn menu_action_context(entries: &[MenuEntry]) -> Option<FocusHandle> {
    let mut handles = entries.iter().filter_map(|entry| match entry {
        MenuEntry::Item(item) => item.shortcut.as_ref().cloned(),
        MenuEntry::Separator | MenuEntry::Submenu { .. } => None,
    });
    let first = handles.next()?;
    debug_assert!(
        handles.all(|handle| handle == first),
        "every shortcut in one menu must resolve against the same focus handle"
    );
    Some(first)
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{AppMenu, AppMenuItem, MAX_MENU_COMMANDS};
    use gpui_kit::assets::IconName;
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
    use gpui_kit::component::v_flex;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        Window, point, px,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{ThemePreference, ThemeRegistry};

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn menu_with_items(count: usize) -> AppMenu {
        (0..count).fold(AppMenu::new(), |menu, index| {
            menu.item(AppMenuItem::new(format!("command-{index}")))
        })
    }

    struct MenuHost(Entity<PopupMenu>);

    impl Render for MenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex().size_full().child(self.0.clone())
        }
    }

    #[test]
    #[should_panic(expected = "at most")]
    fn rejects_thirteen_commands_in_debug() {
        menu_with_items(MAX_MENU_COMMANDS + 1).debug_assert_shape();
    }

    #[test]
    fn keeps_nested_submenus_in_shape() {
        let nested =
            AppMenu::new().submenu("deeper", AppMenu::new().item(AppMenuItem::new("command")));
        let menu = AppMenu::new().submenu("first", nested);
        assert!(menu.has_submenu());
        menu.debug_assert_shape();
    }

    #[test]
    fn separators_do_not_count_as_commands() {
        let menu = menu_with_items(MAX_MENU_COMMANDS)
            .separator()
            .separator()
            .item(AppMenuItem::new("last"));
        assert_eq!(menu.command_count(), MAX_MENU_COMMANDS + 1);
        assert_eq!(menu.normalized().len(), MAX_MENU_COMMANDS + 2);
        menu_with_items(MAX_MENU_COMMANDS)
            .separator()
            .separator()
            .debug_assert_shape();
    }

    #[test]
    fn menu_items_accept_kit_icons_and_concepts() {
        let kit = AppMenuItem::new("kit")
            .icon(IconName::Check)
            .into_popup_item();
        let concept = AppMenuItem::new("concept")
            .concept(crate::design::icons::Concept::Delete)
            .into_popup_item();
        let plain = AppMenuItem::new("plain").into_popup_item();
        assert!(matches!(kit, PopupMenuItem::Item { icon: Some(_), .. }));
        assert!(matches!(concept, PopupMenuItem::Item { icon: Some(_), .. }));
        assert!(matches!(plain, PopupMenuItem::Item { icon: None, .. }));
    }

    #[test]
    fn disabled_menu_command_cannot_dispatch() {
        let item = AppMenuItem::new("Delete").disabled(true).into_popup_item();
        assert!(matches!(item, PopupMenuItem::Item { disabled: true, .. }));
    }

    #[gpui_kit::test]
    fn keyboard_activates_a_checked_command_with_an_icon(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let build_clicks = clicks.clone();
        let (_, window) = cx.add_window_view(|window, cx| {
            MenuHost(PopupMenu::build(window, cx, move |menu, window, cx| {
                AppMenu::new()
                    .item(
                        AppMenuItem::new("Checked")
                            .icon(IconName::Check)
                            .checked(true)
                            .on_select(move |_, _, _| build_clicks.set(build_clicks.get() + 1)),
                    )
                    .build_in(menu, window, cx)
            }))
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            eprintln!("viewport {:?}", window.viewport_size());
            window.click_at("popup-menu", point(px(2.), px(2.)), cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
        assert_eq!(clicks.get(), 1);
    }

    #[gpui_kit::test]
    fn keyboard_opens_a_submenu_and_focuses_its_first_command(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let nested_clicks = Rc::new(Cell::new(0));
        let build_clicks = nested_clicks.clone();
        let (_, window) = cx.add_window_view(|window, cx| {
            MenuHost(PopupMenu::build(window, cx, move |menu, window, cx| {
                AppMenu::new()
                    .item(AppMenuItem::new("Checked").checked(true))
                    .submenu(
                        "More",
                        AppMenu::new()
                            .item(AppMenuItem::new("Nested").on_select(move |_, _, _| {
                                build_clicks.set(build_clicks.get() + 1)
                            })),
                    )
                    .build_in(menu, window, cx)
            }))
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            eprintln!("viewport {:?}", window.viewport_size());
            window.click_at("popup-menu", point(px(2.), px(2.)), cx);
            window.press("down", cx);
            window.press("down", cx);
            window.press("right", cx);
            window.press("enter", cx);
            window.press("enter", cx);
        });
        assert_eq!(nested_clicks.get(), 1);
    }
}
