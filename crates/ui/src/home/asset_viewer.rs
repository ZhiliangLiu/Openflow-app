use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    action_button, alert_dialog_style, dialog_style, dialog_width, icon_button, typography,
};
use crate::state::ErrorCenter;

const VIEWER_WIDTH_FILL: f32 = 0.5;
const VIEWER_HEIGHT_FILL: f32 = 0.55;
const VIEWER_PADDING: f32 = 20.0;
const TITLE_OVERLAY_RESERVE: f32 = 144.0;
const ZOOM_STEP: f32 = 1.25;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;

struct ImageViewer {
    handle: app::AppHandle,
    paths: Vec<app::AssetPath>,
    index: usize,
    bucket: u16,
    base_width: f32,
    base_height: f32,
    zoom: f32,
    pan: Point<Pixels>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    frames: HashMap<usize, Arc<Image>>,
    generation: u64,
    focus_handle: FocusHandle,
    decode_task: Option<Task<()>>,
}

fn asset_name(path: &app::AssetPath) -> SharedString {
    path.as_str()
        .rsplit('/')
        .next()
        .unwrap_or(path.as_str())
        .to_owned()
        .into()
}

fn normal_text_flow<E: Styled>(mut element: E) -> E {
    element.text_style().line_clamp = Some(usize::MAX);
    element.whitespace_normal()
}

fn reveal_asset(handle: app::AppHandle, path: std::path::PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        if let Err(error) = handle.reveal_storage_path(path).await {
            logging::warn!(error.code = %error.code(), "asset reveal failed");
            cx.update(|cx| {
                ErrorCenter::report("assets.reveal", error, cx);
            });
        }
    })
    .detach();
}

impl ImageViewer {
    fn previous(&mut self, cx: &mut Context<Self>) {
        if self.paths.is_empty() {
            return;
        }
        self.index = (self.index + self.paths.len() - 1) % self.paths.len();
        self.pan = Point::default();
        self.load_neighbours(cx);
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.paths.is_empty() {
            return;
        }
        self.index = (self.index + 1) % self.paths.len();
        self.pan = Point::default();
        self.load_neighbours(cx);
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    fn fit(&mut self) {
        self.zoom = 1.0;
        self.pan = Point::default();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "left" => {
                self.previous(cx);
                cx.stop_propagation();
            }
            "right" => {
                self.next(cx);
                cx.stop_propagation();
            }
            "escape" => {
                window.close_dialog(cx);
                cx.stop_propagation();
            }
            "=" | "+" => {
                self.zoom_by(ZOOM_STEP);
                cx.notify();
                cx.stop_propagation();
            }
            "-" => {
                self.zoom_by(1.0 / ZOOM_STEP);
                cx.notify();
                cx.stop_propagation();
            }
            "0" => {
                self.fit();
                cx.notify();
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn load_neighbours(&mut self, cx: &mut Context<Self>) {
        if self.paths.is_empty() {
            return;
        }
        let last = self.paths.len() - 1;
        let start = self.index.saturating_sub(1);
        let end = (self.index + 1).min(last);
        self.frames.retain(|index, _| (start..=end).contains(index));
        let wanted = (start..=end)
            .filter(|index| !self.frames.contains_key(index))
            .filter_map(|index| self.paths.get(index).map(|path| (index, path.clone())))
            .collect::<Vec<_>>();
        if wanted.is_empty() {
            return;
        }
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        let handle = self.handle.clone();
        let bucket = self.bucket;
        self.decode_task = Some(cx.spawn(async move |this, cx| {
            for (index, path) in wanted {
                let source = match handle.asset_file_source(&path).await {
                    Ok(source) => source,
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "asset preview source unavailable"
                        );
                        continue;
                    }
                };
                let absolute = source.absolute_path().to_path_buf();
                let decoded = cx
                    .background_spawn(async move { decode_display(&absolute, bucket) })
                    .await;
                let Some(image) = decoded else {
                    logging::warn!(index, "asset preview could not be decoded");
                    continue;
                };
                let Some(this) = this.upgrade() else {
                    return;
                };
                let applied = this.update(cx, |viewer, cx| {
                    if viewer.generation != generation {
                        return false;
                    }
                    viewer.frames.insert(index, image);
                    cx.notify();
                    true
                });
                if !applied {
                    return;
                }
            }
        }));
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: SharedString,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        action_button(id, true, cx)
            .ghost()
            .icon(Icon::new(icon))
            .label(label)
            .on_click(cx.listener(move |viewer, _, _, cx| handler(viewer, cx)))
    }
}

fn decode_display(path: &Path, bucket: u16) -> Option<Arc<Image>> {
    let image = image::open(path).ok()?;
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return None;
    }
    let target = u32::from(bucket.max(1));
    let scale = (target as f32 / width.max(height) as f32).min(1.0);
    let scaled = if scale < 1.0 {
        image.resize(
            (width as f32 * scale).max(1.0) as u32,
            (height as f32 * scale).max(1.0) as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    let mut buffer = std::io::Cursor::new(Vec::new());
    scaled.write_to(&mut buffer, image::ImageFormat::Png).ok()?;
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        buffer.into_inner(),
    )))
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let text_muted = theme.colors.text.muted;
        let border_default = theme.colors.border.default;
        let surface_sunken = theme.colors.surface.sunken;
        let border_width = theme.style.border.width;
        let radius_md = theme.style.radius.md;
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let margin = (viewport_width / 8.0).min(24.0);
        let available_width = (viewport_width - margin * 2.0 - 42.0).max(1.0);
        let available_height = (viewport_height - margin * 2.0 - 152.0).max(1.0);
        let base_width = self.base_width.min(available_width);
        let base_height = self.base_height.min(available_height);
        let filename = self
            .paths
            .get(self.index)
            .map(asset_name)
            .unwrap_or_default();
        let zoom_text = format!("{:.0}%", self.zoom * 100.0);
        let image = self.frames.get(&self.index).cloned();
        let has_image = image.is_some();
        let width = base_width * self.zoom;
        let height = base_height * self.zoom;
        let offset_x = (base_width - width) / 2.0 + f32::from(self.pan.x);
        let offset_y = (base_height - height) / 2.0 + f32::from(self.pan.y);
        let previous_label = SharedString::from(t!("assets.viewer.previous").into_owned());
        let next_label = SharedString::from(t!("assets.viewer.next").into_owned());
        let zoom_in_label = SharedString::from(t!("assets.viewer.zoom_in").into_owned());
        let zoom_out_label = SharedString::from(t!("assets.viewer.zoom_out").into_owned());
        let fit_label = SharedString::from(t!("assets.viewer.fit").into_owned());
        v_flex()
            .id("asset-image-viewer")
            .track_focus(&self.focus_handle)
            .tab_stop(true)
            .aria_label(filename.clone())
            .w(px(base_width))
            .gap_2()
            .on_key_down(cx.listener(|viewer, event: &KeyDownEvent, window, cx| {
                viewer.on_key_down(event, window, cx);
            }))
            .child(
                div()
                    .relative()
                    .w(px(base_width))
                    .h(px(base_height))
                    .overflow_hidden()
                    .rounded(radius_md)
                    .border(border_width)
                    .border_color(border_default)
                    .bg(surface_sunken)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|viewer, event: &MouseDownEvent, _, cx| {
                            viewer.drag = Some((event.position, viewer.pan));
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|viewer, event: &MouseMoveEvent, _, cx| {
                        if let Some((origin, base)) = viewer.drag {
                            viewer.pan = Point::new(
                                base.x + (event.position.x - origin.x),
                                base.y + (event.position.y - origin.y),
                            );
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|viewer, _, _, cx| {
                            viewer.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_scroll(cx.listener(|viewer, event: &ScrollEvent, _, cx| {
                        let delta = match event.delta {
                            ScrollDelta::Pixels(delta) => f32::from(delta.y),
                            ScrollDelta::Lines(delta) => delta.y * 40.0,
                        };
                        viewer.zoom_by((delta * 0.002).exp());
                        cx.notify();
                    }))
                    .when_some(image, |frame, image| {
                        frame.child(
                            div()
                                .absolute()
                                .left(px(offset_x))
                                .top(px(offset_y))
                                .w(px(width))
                                .h(px(height))
                                .child(img(image).size_full().object_fit(ObjectFit::Contain)),
                        )
                    })
                    .when(!has_image, |frame| {
                        frame.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    typography(
                                        Label::new(t!("assets.viewer.title")),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(text_muted),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(self.toolbar_button(
                        "asset-viewer-previous",
                        IconName::ChevronLeft,
                        previous_label,
                        cx,
                        |viewer, cx| viewer.previous(cx),
                    ))
                    .child(self.toolbar_button(
                        "asset-viewer-next",
                        IconName::ChevronRight,
                        next_label,
                        cx,
                        |viewer, cx| viewer.next(cx),
                    ))
                    .child(div().flex_1())
                    .child(
                        icon_button(
                            "asset-viewer-zoom-out",
                            Icon::new(IconName::Minus),
                            zoom_out_label,
                            true,
                            cx,
                        )
                        .on_click(cx.listener(|viewer, _, _, cx| {
                            viewer.zoom_by(1.0 / ZOOM_STEP);
                            cx.notify();
                        })),
                    )
                    .child(
                        typography(Label::new(zoom_text), TypographyRole::Caption, size, cx)
                            .text_color(text_muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        icon_button(
                            "asset-viewer-zoom-in",
                            Icon::new(IconName::Plus),
                            zoom_in_label,
                            true,
                            cx,
                        )
                        .on_click(cx.listener(|viewer, _, _, cx| {
                            viewer.zoom_by(ZOOM_STEP);
                            cx.notify();
                        })),
                    )
                    .child(
                        action_button("asset-viewer-fit", true, cx)
                            .ghost()
                            .label(fit_label)
                            .on_click(cx.listener(|viewer, _, _, cx| {
                                viewer.fit();
                                cx.notify();
                            })),
                    ),
            )
    }
}

pub fn open_image_viewer(
    handle: app::AppHandle,
    paths: Vec<app::AssetPath>,
    initial_index: usize,
    window: &mut Window,
    cx: &mut App,
) {
    if paths.is_empty() {
        return;
    }
    let index = initial_index.min(paths.len() - 1);
    let viewport = window.viewport_size();
    let base_width = (f32::from(viewport.width) * VIEWER_WIDTH_FILL).clamp(320.0, 900.0);
    let base_height = (f32::from(viewport.height) * VIEWER_HEIGHT_FILL).clamp(240.0, 620.0);
    let bucket = (base_width.max(base_height) * window.scale_factor())
        .clamp(256.0, 4096.0)
        .round() as u16;
    let viewer = cx.new(move |cx| {
        let mut viewer = ImageViewer {
            handle,
            paths,
            index,
            bucket,
            base_width,
            base_height,
            zoom: 1.0,
            pan: Point::default(),
            drag: None,
            frames: HashMap::new(),
            generation: 0,
            focus_handle: cx.focus_handle(),
            decode_task: None,
        };
        viewer.load_neighbours(cx);
        viewer
    });
    let focus = viewer.read(cx).focus_handle.clone();
    let preferred_width = base_width + 42.0;
    window.open_dialog(cx, move |dialog, window, cx| {
        let viewer = viewer.clone();
        let (filename, position) = {
            let state = viewer.read(cx);
            let filename = state
                .paths
                .get(state.index)
                .map(asset_name)
                .unwrap_or_default();
            let position = SharedString::from(
                t!(
                    "assets.viewer.position",
                    index = state.index + 1,
                    total = state.paths.len()
                )
                .into_owned(),
            );
            (filename, position)
        };
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let text_muted = theme.colors.text.muted;
        let close_label = SharedString::from(t!("assets.viewer.close").into_owned());
        dialog_style(
            dialog.close_button(false),
            dialog_width(px(preferred_width), window),
            cx,
        )
        .p(px(VIEWER_PADDING))
        .pr(px(VIEWER_PADDING + TITLE_OVERLAY_RESERVE))
        .gap_2()
        .whitespace_nowrap()
        .text_ellipsis()
        .title(filename)
        .content(move |content, _, cx| {
            content
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .pr(px(VIEWER_PADDING))
                .child(
                    h_flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            typography(
                                Label::new(position.clone()),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(text_muted)
                            .flex_shrink_0(),
                        )
                        .child(
                            action_button("asset-viewer-close", true, cx)
                                .ghost()
                                .label(close_label.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        })
        .child(
            normal_text_flow(div())
                .mr(-px(TITLE_OVERLAY_RESERVE))
                .child(viewer),
        )
    });
    window.on_next_frame(move |window, cx| focus.focus(window, cx));
}

pub fn open_video_viewer(
    source: app::AssetFileSource,
    handle: app::AppHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let path = source.absolute_path().to_path_buf();
    let title = asset_name(source.path());
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let reveal_handle = handle.clone();
        let reveal_path = path.clone();
        let ok_handle = handle.clone();
        let ok_path = path.clone();
        alert_dialog_style(alert, dialog_width(px(440.0), window), cx)
            .title(title.clone())
            .description(t!("assets.viewer.video_unavailable"))
            .on_ok(move |_, _, cx| {
                reveal_asset(ok_handle.clone(), ok_path.clone(), cx);
                true
            })
            .footer(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("asset-video-cancel", true, cx)
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        action_button("asset-video-reveal", true, cx)
                            .primary()
                            .label(t!("assets.viewer.reveal"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                reveal_asset(reveal_handle.clone(), reveal_path.clone(), cx);
                            }),
                    ),
            )
    });
}
