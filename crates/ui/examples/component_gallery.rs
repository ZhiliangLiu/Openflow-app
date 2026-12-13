use gpui_kit::{
    AppContext as _, Bounds, SharedString, TitlebarOptions, WindowBounds, WindowOptions, point, px,
    size,
};
use ui::assets::AppAssets;
use ui::design::playground::{self, ComponentGalleryView};

fn main() {
    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);
        playground::init(cx);
        let bounds = Bounds::new(point(px(64.0), px(64.0)), size(px(1360.0), px(860.0)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::new_static("Openflow Component Gallery")),
                ..TitlebarOptions::default()
            }),
            window_min_size: Some(size(px(960.0), px(700.0))),
            app_id: Some("openflow-component-gallery".to_owned()),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| ComponentGalleryView::new(window, cx))
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
