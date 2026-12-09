extern crate gpui_kit as gpui;

use std::rc::Rc;

use app::AssetType;
use gpui::component::{Disableable as _, Icon, Sizable as _, Size, Tooltip, h_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::cache::ThumbnailPresentation;
use super::frame::{MediaFit, MediaFrame, MediaItem, type_label};
use super::icons::{Concept, asset_type, concept};
use crate::design::{icon_button, typography};

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct AttachmentChip {
    id: ElementId,
    attachment: MediaItem,
    presentation: Option<ThumbnailPresentation>,
    disabled: bool,
    size: Option<Size>,
    on_remove: Option<Rc<ClickHandler>>,
}

impl AttachmentChip {
    pub fn new(id: impl Into<ElementId>, attachment: MediaItem) -> Self {
        Self {
            id: id.into(),
            attachment,
            presentation: None,
            disabled: false,
            size: None,
            on_remove: None,
        }
    }

    pub fn presentation(mut self, presentation: ThumbnailPresentation) -> Self {
        self.presentation = Some(presentation);
        self
    }

    pub fn on_remove(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }
}

impl Sizable for AttachmentChip {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for AttachmentChip {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for AttachmentChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let id = self.id.to_string();
        let group = SharedString::from(format!("{id}-attachment"));
        let thumbnail = if self.attachment.asset_type() == AssetType::Image {
            let mut frame = MediaFrame::new(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "raster".into()),
                self.attachment.source().clone(),
            )
            .asset_type(AssetType::Image)
            .fit(MediaFit::Cover)
            .aspect(Some(1.))
            .paint_size(Some(gpui::Size {
                width: px(56.),
                height: px(56.),
            }));
            if let Some(presentation) = self.presentation.clone() {
                frame = frame.presentation(presentation);
            }
            frame.into_any_element()
        } else {
            let (icon, category) = asset_type(self.attachment.asset_type());
            let color = category.map_or(theme.colors.text.secondary, |category| {
                theme.category(category)
            });
            div()
                .size(px(56.))
                .rounded(theme.style.radius.sm)
                .bg(theme.state_layer(theme.colors.surface.raised, theme::Interaction::Rest))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).size(px(20.)).text_color(color))
                .into_any_element()
        };
        let mut remove = None;
        if let Some(handler) = self.on_remove.clone() {
            let label = rust_i18n::t!("media.attachment.remove", name = self.attachment.label())
                .into_owned();
            remove = Some(
                div()
                    .opacity(0.)
                    .group_hover(group.clone(), |style| style.opacity(1.))
                    .child(
                        icon_button::IconButton::new(
                            ElementId::NamedChild(
                                std::sync::Arc::new(self.id.clone()),
                                "remove".into(),
                            ),
                            concept(Concept::Close),
                            label,
                        )
                        .with_size(Size::XSmall)
                        .disabled(self.disabled)
                        .on_click(move |event, window, cx| {
                            if self.disabled {
                                return;
                            }
                            cx.stop_propagation();
                            handler(event, window, cx);
                        }),
                    ),
            );
        }
        h_flex()
            .id(self.id.clone())
            .group(group)
            .gap(theme.style.space.control_gap)
            .p(px(theme.style.space.control_gap.as_f32() / 2.))
            .rounded(theme.style.radius.sm)
            .bg(theme.state_layer(theme.colors.surface.raised, theme::Interaction::Rest))
            .border(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .when(self.disabled, |chip| {
                chip.opacity(theme.style.disabled_opacity())
                    .tooltip(|window, cx| {
                        Tooltip::new(rust_i18n::t!("media.card.unavailable").into_owned())
                            .build(window, cx)
                    })
            })
            .child(thumbnail)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(theme.style.space.control_gap.as_f32() / 2.))
                    .child(
                        typography(
                            div().max_w(px(180.)).truncate(),
                            TypographyRole::Body,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(self.attachment.label().clone()),
                    )
                    .child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(type_label(self.attachment.asset_type())),
                    ),
            )
            .when_some(remove, |chip, remove| chip.child(remove))
    }
}
