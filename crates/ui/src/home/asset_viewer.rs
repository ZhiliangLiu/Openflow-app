use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;
use crate::state::ErrorCenter;

const VIEWER_FILL: f32 = 0.8;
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.paths.len();
        let position = t!(
            "assets.viewer.position",
            index = self.index + 1,
            total = total
        )
        .into_owned();
        let zoom_text = format!("{:.0}%", self.zoom * 100.0);
        let image = self.frames.get(&self.index).cloned();
        let has_image = image.is_some();
        let width = self.base_width * self.zoom;
        let height = self.base_height * self.zoom;
        let offset_x = (self.base_width - width) / 2.0 + f32::from(self.pan.x);
        let offset_y = (self.base_height - height) / 2.0 + f32::from(self.pan.y);
        let previous_label = SharedString::from(t!("assets.viewer.previous").into_owned());
        let next_label = SharedString::from(t!("assets.viewer.next").into_owned());
        let zoom_in_label = SharedString::from(t!("assets.viewer.zoom_in").into_owned());
        let zoom_out_label = SharedString::from(t!("assets.viewer.zoom_out").into_owned());
        let close_label = SharedString::from(t!("assets.viewer.close").into_owned());
        v_flex()
            .id("asset-image-viewer")
            .track_focus(&self.focus_handle)
            .tab_stop(true)
            .gap_2()
            .on_key_down(cx.listener(|viewer, event: &KeyDownEvent, window, cx| {
                viewer.on_key_down(event, window, cx);
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Label::new(position).text_sm())
                    .child(div().flex_1())
                    .child(
                        Label::new(zoom_text)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .relative()
                    .w(px(self.base_width))
                    .h(px(self.base_height))
                    .overflow_hidden()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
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
                                    Label::new(t!("assets.viewer.title"))
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("asset-viewer-previous")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::ChevronLeft))
                            .tooltip(previous_label.clone())
                            .accessibility_label(previous_label)
                            .on_click(cx.listener(|viewer, _, _, cx| viewer.previous(cx))),
                    )
                    .child(
                        Button::new("asset-viewer-zoom-out")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::Minus))
                            .tooltip(zoom_out_label.clone())
                            .accessibility_label(zoom_out_label)
                            .on_click(cx.listener(|viewer, _, _, cx| {
                                viewer.zoom_by(1.0 / ZOOM_STEP);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("asset-viewer-fit")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("assets.viewer.fit"))
                            .on_click(cx.listener(|viewer, _, _, cx| {
                                viewer.fit();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("asset-viewer-zoom-in")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::Plus))
                            .tooltip(zoom_in_label.clone())
                            .accessibility_label(zoom_in_label)
                            .on_click(cx.listener(|viewer, _, _, cx| {
                                viewer.zoom_by(ZOOM_STEP);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("asset-viewer-next")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::ChevronRight))
                            .tooltip(next_label.clone())
                            .accessibility_label(next_label)
                            .on_click(cx.listener(|viewer, _, _, cx| viewer.next(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("asset-viewer-close")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(close_label)
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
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
    let base_width = (f32::from(viewport.width) * VIEWER_FILL).clamp(320.0, 1100.0);
    let base_height = (f32::from(viewport.height) * VIEWER_FILL * 0.72).clamp(240.0, 640.0);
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
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t!("assets.viewer.title"))
            .child(viewer.clone())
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
    window.open_alert_dialog(cx, move |alert, _, _| {
        let handle = handle.clone();
        let path = path.clone();
        alert
            .title(t!("assets.viewer.title"))
            .description(t!("assets.viewer.video_unavailable"))
            .confirm()
            .ok_text(t!("assets.viewer.reveal"))
            .on_ok(move |_, _, cx| {
                let handle = handle.clone();
                let path = path.clone();
                cx.spawn(async move |cx| {
                    if let Err(error) = handle.reveal_storage_path(path).await {
                        logging::warn!(error.code = %error.code(), "asset reveal failed");
                        cx.update(|cx| {
                            ErrorCenter::report("assets.reveal", error, cx);
                        });
                    }
                })
                .detach();
                true
            })
    });
}
