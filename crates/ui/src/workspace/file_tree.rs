use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::{AppState, UiPreferences};

pub struct LeftSidebarPanel {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
}

impl LeftSidebarPanel {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self { app_state, prefs }
    }

    pub fn reveal_path(&mut self, _path: &app::WorkspacePath, _cx: &mut Context<Self>) {}
}

impl Render for LeftSidebarPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = (&self.app_state, &self.prefs);
        v_flex()
            .w(px(240.0))
            .h_full()
            .p_2()
            .gap_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(Label::new(t!("file_tree.tab.files")).text_sm())
            .child(Label::new(t!("file_tree.filter.placeholder")).text_xs())
    }
}

pub struct OutlineView;

impl Render for OutlineView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
