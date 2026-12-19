use gpui_kit::base::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Styled as _, TestSupportExt as _, Window, div,
};
use theme::AppTheme;

#[derive(IntoElement)]
pub struct ComposerFrame {
    id: ElementId,
    focused: bool,
    tray: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl ComposerFrame {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            focused: false,
            tray: None,
            toolbar: None,
            children: Vec::new(),
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn tray(mut self, tray: impl IntoElement) -> Self {
        self.tray = Some(tray.into_any_element());
        self
    }

    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }
}

impl ParentElement for ComposerFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ComposerFrame {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let style = &theme.style;
        let colors = &theme.colors;
        let inset = style.space.field_detail_gap;
        let content_inset = style.space.control_padding_x;
        let border_color = if self.focused {
            colors.border.focus
        } else {
            theme.border_control()
        };
        let hover_border = theme.border_strong();
        let focus_shadow = self
            .focused
            .then(|| theme.composer_focus_shadow(colors.surface.panel));
        v_flex()
            .id(self.id)
            .test_support()
            .relative()
            .w_full()
            .min_w_0()
            .rounded(style.radius.md)
            .bg(colors.surface.sunken)
            .border(style.border.width)
            .border_color(border_color)
            .px(inset)
            .py(inset)
            .gap(inset)
            .overflow_hidden()
            .when(!self.focused, |frame| {
                frame.hover(move |style| style.border_color(hover_border))
            })
            .when_some(focus_shadow, |frame, shadow| frame.shadow(shadow))
            .when_some(self.tray, |frame, tray| {
                frame.child(div().w_full().min_w_0().px(content_inset).child(tray))
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(content_inset)
                    .children(self.children),
            )
            .when_some(self.toolbar, |frame, toolbar| {
                frame.child(div().w_full().min_w_0().child(toolbar))
            })
    }
}
