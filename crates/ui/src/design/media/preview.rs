extern crate gpui_kit as gpui;

use gpui::{
    Context, Entity, IntoElement, ParentElement as _, Pixels, Render, Size, Styled as _,
    Subscription, Window, div, px,
};
use theme::AppTheme;

use super::cache::{ImageMetadata, ThumbnailCache, ThumbnailRequest};
use super::frame::{MediaFit, MediaFrame};
use crate::design::dialog::{dialog_body_max_height_within, dialog_chrome_size};

const PREVIEW_VIEWPORT_FRACTION: f32 = 0.85;

pub(crate) fn preview_display_size(
    natural: Size<Pixels>,
    viewport: Size<Pixels>,
    theme: &AppTheme,
) -> Size<Pixels> {
    if natural.width <= px(0.) || natural.height <= px(0.) {
        return natural;
    }
    let limit = preview_content_limit(theme, viewport);
    let scale = (limit.width / natural.width)
        .min(limit.height / natural.height)
        .min(1.);
    Size {
        width: natural.width * scale,
        height: natural.height * scale,
    }
}

fn preview_content_limit(theme: &AppTheme, viewport: Size<Pixels>) -> Size<Pixels> {
    let chrome = dialog_chrome_size(theme);
    let padding = theme.style.space.panel_padding;
    let border = theme.style.border.width;
    Size {
        width: (viewport.width * PREVIEW_VIEWPORT_FRACTION - chrome.width)
            .min(viewport.width - theme.style.layout.overlay_edge_margin * 2. - padding * 2.)
            .max(px(1.)),
        height: (viewport.height * PREVIEW_VIEWPORT_FRACTION - chrome.height - border)
            .min(
                dialog_body_max_height_within(theme, viewport.height, None) - padding * 2. - border,
            )
            .max(px(1.)),
    }
}

pub(crate) fn preview_dialog_size(
    display: Size<Pixels>,
    viewport: Size<Pixels>,
    theme: &AppTheme,
) -> Size<Pixels> {
    let chrome = dialog_chrome_size(theme);
    let body_chrome = theme.style.space.panel_padding * 2. + theme.style.border.width;
    Size {
        width: (display.width + chrome.width)
            .max(theme.style.layout.dialog_sm)
            .min(viewport.width * PREVIEW_VIEWPORT_FRACTION),
        height: display.height + chrome.height + body_chrome,
    }
}

pub(crate) struct MediaPreview {
    thumbnails: Entity<ThumbnailCache>,
    request: ThumbnailRequest,
    display: Size<Pixels>,
    _thumbnails_subscription: Subscription,
}

impl MediaPreview {
    pub(crate) fn new(
        thumbnails: Entity<ThumbnailCache>,
        request: ThumbnailRequest,
        display: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        Self {
            thumbnails,
            request,
            display,
            _thumbnails_subscription,
        }
    }
}

impl Render for MediaPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let presentation = self.thumbnails.read(cx).presentation(&self.request);
        let display = presentation
            .image_metadata()
            .and_then(ImageMetadata::oriented_size)
            .map(|natural| {
                preview_display_size(natural, window.viewport_size(), cx.global::<AppTheme>())
            })
            .unwrap_or(self.display);
        let aspect = display.width / display.height;
        div().w_full().flex().justify_center().child(
            MediaFrame::new(
                self.request.item.id().clone(),
                self.request.item.source().clone(),
            )
            .asset_type(self.request.item.asset_type())
            .fit(MediaFit::Contain)
            .aspect(Some(aspect))
            .paint_size(Some(display))
            .presentation(presentation),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Pixels, Size, px};
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{PREVIEW_VIEWPORT_FRACTION, preview_content_limit, preview_display_size};
    use crate::design::dialog::dialog_chrome_size;

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn viewport() -> Size<Pixels> {
        Size {
            width: px(1280.),
            height: px(800.),
        }
    }

    fn display(width: f32, height: f32) -> Size<Pixels> {
        preview_display_size(
            Size {
                width: px(width),
                height: px(height),
            },
            viewport(),
            &theme(),
        )
    }

    #[test]
    fn preview_keeps_small_images_at_their_natural_size() {
        assert_eq!(
            display(320., 200.),
            Size {
                width: px(320.),
                height: px(200.),
            }
        );
    }

    #[test]
    fn preview_caps_landscape_images_to_the_viewport_fraction() {
        let theme = theme();
        let viewport = viewport();
        let chrome = dialog_chrome_size(&theme);
        let display = display(4000., 1000.);
        assert!(
            ((display.width + chrome.width - viewport.width * PREVIEW_VIEWPORT_FRACTION) / px(1.))
                .abs()
                < 0.5
        );
        assert!((display.width / display.height - 4.).abs() < 0.001);
    }

    #[test]
    fn preview_caps_portrait_images_by_the_viewport_height() {
        let theme = theme();
        let viewport = viewport();
        let limit = preview_content_limit(&theme, viewport);
        let display = display(2000., 4000.);
        assert!(((display.height - limit.height) / px(1.)).abs() < 0.5);
        assert!((display.width / display.height - 0.5).abs() < 0.001);
    }

    #[test]
    fn preview_keeps_extreme_aspect_ratios_inside_the_cap() {
        let theme = theme();
        let viewport = viewport();
        let limit = preview_content_limit(&theme, viewport);
        for (width, height) in [(10000., 100.), (100., 10000.)] {
            let display = display(width, height);
            assert!(display.width > px(0.) && display.height > px(0.));
            assert!(display.width <= limit.width + px(0.5));
            assert!(display.height <= limit.height + px(0.5));
            assert!((display.width / display.height - width / height).abs() < 0.001);
        }
    }
}
