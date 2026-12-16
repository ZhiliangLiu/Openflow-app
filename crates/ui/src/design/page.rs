use gpui_kit::base::{StyledExt as _, TestSupportExt as _, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::action_button;
use super::hero::HeroHeader;
use super::icons::{Concept, concept};
use super::surface::{Surface, SurfaceVariant, layout_style};
use super::typography;
use crate::layout::{HeightClass, WindowClass};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageWidth {
    Reading,
    #[default]
    Wide,
    Browse,
    Full,
}

impl PageWidth {
    pub fn centered(self) -> bool {
        match self {
            Self::Reading => false,
            Self::Wide | Self::Browse => true,
            Self::Full => false,
        }
    }

    fn max_width(self, theme: &AppTheme) -> Option<Pixels> {
        match self {
            Self::Reading => Some(theme.style.layout.reading_width),
            Self::Wide => Some(theme.style.layout.wide_width),
            Self::Browse => Some(theme.style.layout.browse_max_width),
            Self::Full => None,
        }
    }
}

type BackHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct PageScaffold {
    id: ElementId,
    title: Option<SharedString>,
    count: Option<SharedString>,
    description: Option<SharedString>,
    back: Option<(SharedString, BackHandler)>,
    actions: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    footer: Option<AnyElement>,
    hero: Option<HeroHeader>,
    width: PageWidth,
    scrollable: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl PageScaffold {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            count: None,
            description: None,
            back: None,
            actions: None,
            toolbar: None,
            footer: None,
            hero: None,
            width: PageWidth::default(),
            scrollable: true,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn back(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some((label.into(), Box::new(on_click)));
        self
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn hero(mut self, hero: HeroHeader) -> Self {
        self.hero = Some(hero);
        self
    }

    pub fn width(mut self, width: PageWidth) -> Self {
        self.width = width;
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    fn header(&mut self, theme: &AppTheme, cx: &App) -> Option<AnyElement> {
        if self.hero.is_some() {
            return None;
        }
        let size = theme.style.default_size;
        let title = self
            .title
            .take()
            .map(|title| typography(div(), TypographyRole::PageTitle, size, cx).child(title));
        let count = self.count.take().map(|count| {
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.muted)
                .child(count)
        });
        let back = self.back.take().map(|(label, handler)| {
            action_button((self.id.clone(), "back"), true, cx)
                .ghost()
                .cursor_default()
                .icon(concept(Concept::Back))
                .label(label)
                .on_click(handler)
        });
        let description = self.description.take().map(|description| {
            typography(div(), TypographyRole::Body, size, cx)
                .max_w(theme.style.layout.reading_width)
                .text_color(theme.colors.text.secondary)
                .child(description)
        });
        let actions = self.actions.take();
        if title.is_none()
            && count.is_none()
            && back.is_none()
            && description.is_none()
            && actions.is_none()
        {
            return None;
        }
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .children(back.map(|back| h_flex().items_center().child(back)))
                .when(
                    title.is_some() || count.is_some() || actions.is_some(),
                    |header| {
                        header.child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .min_w_0()
                                .gap(theme.style.space.section_gap)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .min_w_0()
                                        .gap(theme.style.space.control_gap)
                                        .children(title.map(|title| title.min_w_0()))
                                        .children(count.map(|count| count.flex_shrink_0())),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .flex_shrink_0()
                                        .gap(theme.style.space.control_gap)
                                        .children(actions),
                                ),
                        )
                    },
                )
                .children(description)
                .into_any_element(),
        )
    }
}

impl Styled for PageScaffold {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for PageScaffold {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for PageScaffold {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let layout = theme.style.layout;
        let viewport = window.viewport_size();
        let padding_top = match HeightClass::from_height(viewport.height) {
            HeightClass::Short => layout.page_padding_top_compact,
            HeightClass::Regular if self.hero.is_some() => layout.page_padding_top_hero,
            HeightClass::Regular => layout.page_padding_top,
        };
        let padding_x = match WindowClass::from_width(viewport.width) {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let max_width = self.width.max_width(theme);
        let centered = self.width.centered();
        let scrollable = self.scrollable;
        let header = self.header(theme, cx);
        let hero = self.hero.map(IntoElement::into_any_element);
        let toolbar = self.toolbar;
        let footer = self.footer;
        let style = self.style;
        let content = v_flex()
            .w_full()
            .min_w_0()
            .gap(layout.section_gap)
            .pb(layout.page_padding_bottom)
            .when(!scrollable, |column| column.flex_1().min_h_0())
            .children(self.children)
            .into_any_element();
        let body = if scrollable {
            div()
                .id(self.id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(page_column(max_width, centered, content))
        } else {
            div()
                .id(self.id)
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    page_column(max_width, centered, content)
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0(),
                )
        };
        v_flex()
            .size_full()
            .pt(padding_top)
            .px(padding_x)
            .gap(layout.section_gap)
            .when_some(hero.or(header), |page, header| {
                page.child(page_column(max_width, centered, header))
            })
            .when_some(toolbar, |page, toolbar| {
                page.child(page_column(max_width, centered, toolbar))
            })
            .child(body)
            .when_some(footer, |page, footer| {
                page.child(page_column(max_width, centered, footer))
            })
            .refine_style(&layout_style(style))
    }
}

fn page_column(max_width: Option<Pixels>, centered: bool, child: AnyElement) -> Div {
    let column = div().w_full().min_w_0().child(child);
    match (max_width, centered) {
        (Some(width), true) => column.max_w(width).mx_auto(),
        (Some(width), false) => column.max_w(width),
        (None, _) => column,
    }
}

#[derive(IntoElement)]
pub struct SectionHeader {
    title: SharedString,
    description: Option<SharedString>,
    trailing: Option<AnyElement>,
}

impl SectionHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            trailing: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::SectionTitle, size, cx).child(self.title),
                    )
                    .children(self.trailing),
            )
            .when_some(self.description, |header, description| {
                header.child(
                    typography(div(), TypographyRole::Body, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(description),
                )
            })
    }
}

#[derive(IntoElement)]
pub struct FloatingToolbar {
    id: ElementId,
    children: Vec<AnyElement>,
    min_width: Option<Pixels>,
}

impl FloatingToolbar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            children: Vec::new(),
            min_width: None,
        }
    }

    pub fn min_width(mut self, width: impl Into<Pixels>) -> Self {
        self.min_width = Some(width.into());
        self
    }
}

impl ParentElement for FloatingToolbar {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for FloatingToolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let layout = theme.style.layout;
        div().id(self.id).test_support().child(
            Surface::new()
                .variant(SurfaceVariant::Floating)
                .padding(layout.floating_toolbar_padding_x)
                .h(layout.floating_toolbar_height)
                .when_some(self.min_width, |surface, width| surface.min_w(width))
                .child(
                    h_flex()
                        .h_full()
                        .items_center()
                        .gap(layout.floating_toolbar_gap)
                        .children(self.children),
                ),
        )
    }
}

#[derive(IntoElement)]
pub struct ToolbarSeparator;

impl ToolbarSeparator {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ToolbarSeparator {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for ToolbarSeparator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let metrics = theme.style.size_metrics(theme.style.default_size);
        div()
            .w(theme.style.border.width)
            .h(metrics.button_height)
            .flex_shrink_0()
            .bg(theme.colors.border.subtle)
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{FloatingToolbar, PageScaffold, PageWidth};
    use gpui_kit::base::h_flex;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, TestSupportExt as _, Window, div, px, size,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    #[test]
    fn page_widths_use_their_layout_tokens() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let layout = theme.style.layout;
        assert_eq!(
            PageWidth::Reading.max_width(&theme),
            Some(layout.reading_width)
        );
        assert_eq!(PageWidth::Wide.max_width(&theme), Some(layout.wide_width));
        assert_eq!(
            PageWidth::Browse.max_width(&theme),
            Some(layout.browse_max_width)
        );
        assert_eq!(PageWidth::Full.max_width(&theme), None);
        assert!(!PageWidth::Reading.centered());
        assert!(PageWidth::Wide.centered());
        assert!(PageWidth::Browse.centered());
        assert!(!PageWidth::Full.centered());
    }

    struct ReadingHost;

    impl Render for ReadingHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            PageScaffold::new("reading-page")
                .title("Settings")
                .width(PageWidth::Reading)
                .child(
                    div()
                        .id("reading-content")
                        .test_support()
                        .w(px(80.))
                        .h(px(12.)),
                )
        }
    }

    #[gpui_kit::test]
    fn reading_page_stays_left_aligned_with_the_content_padding(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
            theme::install(theme, cx);
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(size(px(1280.), px(800.)));
            Root::new(cx.new(|_| ReadingHost), window, cx)
        });
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        window.update(|window, cx| {
            window.render_frame(cx);
            let content = window.find("reading-content").bounds();
            assert_eq!(content.origin.x, theme.style.layout.page_padding_x);
        });
    }

    struct FixedBodyHost;

    impl Render for FixedBodyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            PageScaffold::new("fixed-page")
                .width(PageWidth::Reading)
                .scrollable(false)
                .child(
                    div()
                        .id("fixed-probe")
                        .test_support()
                        .w_full()
                        .flex_1()
                        .min_h_0(),
                )
        }
    }

    #[gpui_kit::test]
    fn fixed_body_scaffold_fills_the_content_height(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
            theme::install(theme, cx);
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(size(px(1280.), px(800.)));
            Root::new(cx.new(|_| FixedBodyHost), window, cx)
        });
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        window.update(|window, cx| {
            window.render_frame(cx);
            let probe = window.find("fixed-probe").bounds();
            assert_eq!(probe.origin.x, theme.style.layout.page_padding_x);
            assert_eq!(
                probe.size.height,
                px(800.)
                    - theme.style.layout.page_padding_top
                    - theme.style.layout.page_padding_bottom
            );
        });
    }

    struct FloatingToolbarHost;

    impl Render for FloatingToolbarHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.global::<AppTheme>();
            h_flex().child(
                FloatingToolbar::new("floating-toolbar")
                    .min_width(theme.style.layout.zoom_bar_min_width)
                    .child(
                        div()
                            .id("floating-probe")
                            .test_support()
                            .w(px(40.))
                            .h(px(16.)),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn floating_toolbar_uses_layout_tokens(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
            theme::install(theme, cx);
        });
        let (_, window) = cx.add_window_view(|_, _| FloatingToolbarHost);
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        window.update(|window, cx| {
            window.render_frame(cx);
            let bar = window.find("floating-toolbar").bounds();
            let probe = window.find("floating-probe").bounds();
            assert_eq!(bar.size.height, theme.style.layout.floating_toolbar_height);
            assert_eq!(bar.size.width, theme.style.layout.zoom_bar_min_width);
            assert_eq!(probe.center().y, bar.center().y);
        });
    }
}
