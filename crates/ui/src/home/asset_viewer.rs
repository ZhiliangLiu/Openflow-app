use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

struct ImageViewer {
    items: Vec<app::AssetFileSource>,
    index: usize,
}

impl ImageViewer {
    fn current(&self) -> Option<&app::AssetFileSource> {
        self.items.get(self.index)
    }

    fn next(&mut self) {
        if !self.items.is_empty() {
            self.index = (self.index + 1) % self.items.len();
        }
    }

    fn previous(&mut self) {
        if !self.items.is_empty() {
            self.index = (self.index + self.items.len() - 1) % self.items.len();
        }
    }
}

impl Render for ImageViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.current().cloned();
        let label = current
            .as_ref()
            .map(|source| {
                format!(
                    "{}  {}/{}",
                    source.path().as_str(),
                    self.index + 1,
                    self.items.len()
                )
            })
            .unwrap_or_default();
        v_flex()
            .gap_2()
            .child(Label::new(label).text_sm())
            .when_some(current, |view, source| {
                view.child(
                    img(source.absolute_path().to_path_buf())
                        .max_h(px(560.0))
                        .object_fit(ObjectFit::Contain),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("asset-viewer-previous")
                            .ghost()
                            .label(t!("assets.viewer.previous"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.previous();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("asset-viewer-next")
                            .ghost()
                            .label(t!("assets.viewer.next"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.next();
                                cx.notify();
                            })),
                    )
                    .child(
                        Label::new(
                            t!(
                                "assets.viewer.position",
                                index = self.index + 1,
                                total = self.items.len()
                            )
                            .into_owned(),
                        )
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                    ),
            )
    }
}

pub fn open_image_viewer(
    items: Vec<app::AssetFileSource>,
    initial_ix: usize,
    window: &mut Window,
    cx: &mut App,
) {
    if items.is_empty() {
        return;
    }
    let index = initial_ix.min(items.len().saturating_sub(1));
    let viewer = cx.new(|_| ImageViewer { items, index });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t!("assets.viewer.title"))
            .child(viewer.clone())
    });
}

pub fn open_video_viewer(_source: app::AssetFileSource, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(t!("assets.viewer.title"))
            .description(t!("assets.viewer.video_unavailable").into_owned())
    });
}
