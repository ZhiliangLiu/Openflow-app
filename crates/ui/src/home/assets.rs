use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::node_card::ThumbnailCache;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};

pub struct AssetLibraryView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    thumbnails: Option<Entity<ThumbnailCache>>,
    sidebar: bool,
}

impl AssetLibraryView {
    pub fn new_page(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            app_state,
            prefs,
            thumbnails: None,
            sidebar: false,
        }
    }

    pub fn new_sidebar_browser(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            app_state,
            prefs,
            thumbnails: None,
            sidebar: true,
        }
    }

    pub fn with_thumbnails(mut self, thumbnails: Entity<ThumbnailCache>) -> Self {
        self.thumbnails = Some(thumbnails);
        self
    }
}

impl gpui_kit::EventEmitter<Navigate> for AssetLibraryView {}

impl Render for AssetLibraryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = (&self.app_state, &self.prefs, &self.thumbnails);
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .when(!self.sidebar, |view| {
                view.child(Label::new(t!("assets.title")).text_2xl())
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("assets-new-folder")
                            .ghost()
                            .label(t!("assets.action.new_folder")),
                    )
                    .child(
                        Button::new("assets-import")
                            .ghost()
                            .label(t!("assets.action.import")),
                    ),
            )
            .child(
                Label::new(t!("assets.detail.drag_hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .when(!self.sidebar, |view| {
                view.child(
                    Button::new("assets-back")
                        .ghost()
                        .label(t!("shell.sidebar.home"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Home));
                        })),
                )
            })
    }
}
