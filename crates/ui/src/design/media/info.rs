extern crate gpui_kit as gpui;

use std::rc::Rc;

use gpui::component::description_list::{DescriptionItem, DescriptionList};
use gpui::component::{Icon, Sizable, Size, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::frame::{MediaItem, MediaMetadata};
use crate::design::icons::{Concept, concept};
use crate::design::{action_button, icon_button, typography};

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);
type ChangeHandler = dyn Fn(&bool, &mut Window, &mut App);

const PROMPT_LINES: usize = 4;

#[derive(Clone, Debug, Default)]
pub struct Provenance {
    model: Option<SharedString>,
    prompt: Option<SharedString>,
    parameters: Option<SharedString>,
    generated_ms: Option<u64>,
    source_node: Option<SharedString>,
    cost: Option<(f64, SharedString, bool)>,
}

impl Provenance {
    pub fn new(model: impl Into<SharedString>, prompt: impl Into<SharedString>) -> Self {
        Self {
            model: Some(model.into()),
            prompt: Some(prompt.into()),
            parameters: None,
            generated_ms: None,
            source_node: None,
            cost: None,
        }
    }

    pub fn parameters(mut self, parameters: impl Into<SharedString>) -> Self {
        self.parameters = Some(parameters.into());
        self
    }

    pub fn generated_ms(mut self, time: u64) -> Self {
        self.generated_ms = Some(time);
        self
    }

    pub fn source_node(mut self, label: impl Into<SharedString>) -> Self {
        self.source_node = Some(label.into());
        self
    }

    pub fn cost(mut self, amount: f64, currency: impl Into<SharedString>, estimate: bool) -> Self {
        self.cost = Some((amount, currency.into(), estimate));
        self
    }
}

pub(crate) fn clip_lines(text: &str, limit: usize) -> (String, bool) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= limit {
        return (text.to_owned(), false);
    }
    (lines[..limit].join("\n"), true)
}

fn label(text: impl AsRef<str>, size: Size, cx: &App) -> AnyElement {
    typography(div(), TypographyRole::Caption, size, cx)
        .text_color(cx.global::<AppTheme>().colors.text.secondary)
        .child(SharedString::from(text.as_ref()))
        .into_any_element()
}

fn value(text: impl AsRef<str>, size: Size, cx: &App) -> AnyElement {
    typography(div().min_w_0(), TypographyRole::Body, size, cx)
        .text_color(cx.global::<AppTheme>().colors.text.primary)
        .child(SharedString::from(text.as_ref()))
        .into_any_element()
}

fn metadata_value(text: String, size: Size, cx: &App) -> AnyElement {
    typography(div(), TypographyRole::Metadata, size, cx)
        .text_color(cx.global::<AppTheme>().colors.text.primary)
        .child(SharedString::from(text))
        .into_any_element()
}

fn image_rows(metadata: &MediaMetadata, size: Size, cx: &App) -> Vec<DescriptionItem> {
    let mut rows = Vec::new();
    let dimensions = metadata
        .dimensions
        .or_else(|| metadata.image.as_ref().map(|image| image.dimensions()));
    if let Some((width, height)) = dimensions {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.dimensions"), size, cx)).value(
                metadata_value(crate::format::dimensions(width, height), size, cx),
            ),
        );
    }
    if let Some(format) = metadata.format.clone() {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.format"), size, cx))
                .value(value(format, size, cx)),
        );
    }
    if let Some(bytes) = metadata.bytes {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.size"), size, cx))
                .value(metadata_value(crate::format::size(bytes), size, cx)),
        );
    }
    if let Some(image) = metadata.image.as_ref() {
        let color: SharedString = if image.has_icc_profile() {
            rust_i18n::t!("media.info.profile").into_owned().into()
        } else if image.has_alpha() {
            let srgb = rust_i18n::t!("media.info.srgb");
            rust_i18n::t!("media.info.alpha", color = srgb)
                .into_owned()
                .into()
        } else {
            rust_i18n::t!("media.info.srgb").into_owned().into()
        };
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.color"), size, cx))
                .value(value(color, size, cx)),
        );
    }
    if let Some(modified) = metadata.modified_ms
        && let Some(text) = crate::format::exact_timestamp(modified)
    {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.modified"), size, cx))
                .value(metadata_value(text, size, cx)),
        );
    }
    rows
}

fn video_rows(metadata: &MediaMetadata, size: Size, cx: &App) -> Vec<DescriptionItem> {
    let mut rows = Vec::new();
    if let Some(duration) = metadata.duration {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.duration"), size, cx)).value(
                metadata_value(crate::format::media_duration(duration), size, cx),
            ),
        );
    }
    if let Some((width, height)) = metadata.dimensions {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.dimensions"), size, cx)).value(
                metadata_value(crate::format::dimensions(width, height), size, cx),
            ),
        );
    }
    if let Some(rate) = metadata.frame_rate {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.frame_rate"), size, cx))
                .value(metadata_value(crate::format::frame_rate(rate), size, cx)),
        );
    }
    if let Some(codec) = metadata.codec.clone() {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.codec"), size, cx))
                .value(value(codec, size, cx)),
        );
    }
    if let Some(bytes) = metadata.bytes {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.size"), size, cx))
                .value(metadata_value(crate::format::size(bytes), size, cx)),
        );
    }
    if let Some(modified) = metadata.modified_ms
        && let Some(text) = crate::format::exact_timestamp(modified)
    {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.modified"), size, cx))
                .value(metadata_value(text, size, cx)),
        );
    }
    rows
}

fn audio_rows(metadata: &MediaMetadata, size: Size, cx: &App) -> Vec<DescriptionItem> {
    let mut rows = Vec::new();
    if let Some(duration) = metadata.duration {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.duration"), size, cx)).value(
                metadata_value(crate::format::media_duration(duration), size, cx),
            ),
        );
    }
    if let Some(hertz) = metadata.sample_rate {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.sample_rate"), size, cx))
                .value(metadata_value(crate::format::sample_rate(hertz), size, cx)),
        );
    }
    if let Some(channels) = metadata.channels {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.channels"), size, cx)).value(
                metadata_value(crate::format::integer(channels.into()), size, cx),
            ),
        );
    }
    if let Some(format) = metadata.format.clone() {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.info.format"), size, cx))
                .value(value(format, size, cx)),
        );
    }
    if let Some(bytes) = metadata.bytes {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.size"), size, cx))
                .value(metadata_value(crate::format::size(bytes), size, cx)),
        );
    }
    if let Some(modified) = metadata.modified_ms
        && let Some(text) = crate::format::exact_timestamp(modified)
    {
        rows.push(
            DescriptionItem::new(label(rust_i18n::t!("media.grid.modified"), size, cx))
                .value(metadata_value(text, size, cx)),
        );
    }
    rows
}

#[derive(IntoElement)]
pub struct MediaInfo {
    entry: MediaItem,
    provenance: Option<Provenance>,
    now_ms: u64,
    expanded: bool,
    size: Option<Size>,
    on_change: Option<Rc<ChangeHandler>>,
    on_locate: Option<Rc<ClickHandler>>,
}

impl MediaInfo {
    pub fn new(entry: MediaItem) -> Self {
        Self {
            entry,
            provenance: None,
            now_ms: 0,
            expanded: false,
            size: None,
            on_change: None,
            on_locate: None,
        }
    }

    pub fn provenance(mut self, provenance: Option<Provenance>) -> Self {
        self.provenance = provenance;
        self
    }

    pub fn now_ms(mut self, now: u64) -> Self {
        self.now_ms = now;
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_locate(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_locate = Some(Rc::new(handler));
        self
    }
}

impl Sizable for MediaInfo {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl RenderOnce for MediaInfo {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let mut rows = match self.entry.asset_type() {
            app::AssetType::Image => image_rows(self.entry.metadata_ref(), size, cx),
            app::AssetType::Video => video_rows(self.entry.metadata_ref(), size, cx),
            app::AssetType::Audio => audio_rows(self.entry.metadata_ref(), size, cx),
            _ => image_rows(self.entry.metadata_ref(), size, cx),
        };
        if let Some(provenance) = self.provenance.clone() {
            if let Some(model) = provenance.model.clone() {
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.model"), size, cx))
                        .value(value(model, size, cx)),
                );
            }
            if let Some(prompt) = provenance.prompt.clone() {
                let wrapped =
                    crate::design::wrap_text(&prompt, TypographyRole::Body, size, px(320.), cx);
                let limit = if self.expanded {
                    usize::MAX
                } else {
                    PROMPT_LINES
                };
                let (text, clipped) = clip_lines(&wrapped, limit);
                let prompt_element = typography(div().min_w_0(), TypographyRole::Body, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(SharedString::from(text))
                    .into_any_element();
                let copy = icon_button::IconButton::new(
                    ElementId::NamedChild(
                        std::sync::Arc::new(self.entry.id().clone()),
                        "copy".into(),
                    ),
                    concept(Concept::Copy),
                    rust_i18n::t!("media.info.copy").into_owned(),
                )
                .with_size(Size::XSmall)
                .confirming(Icon::new(concept(Concept::Copied)))
                .on_click({
                    let prompt = prompt.clone();
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt.to_string()));
                    }
                });
                let toggle = if clipped || self.expanded {
                    let on_change = self.on_change.clone();
                    let expanded = self.expanded;
                    let mut button = action_button(
                        ElementId::NamedChild(
                            std::sync::Arc::new(self.entry.id().clone()),
                            "prompt-toggle".into(),
                        ),
                        true,
                        cx,
                    )
                    .label(if expanded {
                        SharedString::from(rust_i18n::t!("media.info.collapse").into_owned())
                    } else {
                        SharedString::from(rust_i18n::t!("media.info.expand").into_owned())
                    });
                    if let Some(handler) = on_change {
                        button = button.on_click(move |_event, window, cx| {
                            handler(&!expanded, window, cx);
                        });
                    }
                    Some(button)
                } else {
                    None
                };
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.prompt"), size, cx))
                        .value(
                            v_flex()
                                .gap(theme.style.space.control_gap)
                                .child(prompt_element)
                                .child(
                                    v_flex()
                                        .gap(theme.style.space.control_gap)
                                        .child(copy)
                                        .when_some(toggle, |column, toggle| column.child(toggle)),
                                )
                                .into_any_element(),
                        ),
                );
            }
            if let Some(parameters) = provenance.parameters.clone() {
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.parameters"), size, cx))
                        .value(value(parameters, size, cx)),
                );
            }
            if let Some(time) = provenance.generated_ms {
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.generated"), size, cx))
                        .value(metadata_value(
                            crate::format::date_time(time, self.now_ms),
                            size,
                            cx,
                        )),
                );
            }
            if let Some(source) = provenance.source_node.clone() {
                let on_locate = self.on_locate.clone();
                let element = typography(div().min_w_0(), TypographyRole::Body, size, cx)
                    .text_color(theme.colors.accent.text)
                    .child(source.clone())
                    .into_any_element();
                let cell = if let Some(handler) = on_locate {
                    div()
                        .id(ElementId::NamedChild(
                            std::sync::Arc::new(self.entry.id().clone()),
                            "locate".into(),
                        ))
                        .child(element)
                        .on_click(move |event, window, cx| handler(event, window, cx))
                        .into_any_element()
                } else {
                    element
                };
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.source_node"), size, cx))
                        .value(cell),
                );
            }
            if let Some((amount, currency, estimate)) = provenance.cost.clone() {
                rows.push(
                    DescriptionItem::new(label(rust_i18n::t!("media.info.cost"), size, cx)).value(
                        value(crate::format::cost(amount, &currency, estimate), size, cx),
                    ),
                );
            }
        }
        DescriptionList::horizontal()
            .columns(1)
            .bordered(false)
            .label_width(px(88.))
            .with_size(size)
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_lines_keeps_four_measured_lines_and_reports_more() {
        let wrapped = "one\ntwo\nthree\nfour\nfive\nsix";
        let (text, clipped) = clip_lines(wrapped, PROMPT_LINES);
        assert_eq!(text, "one\ntwo\nthree\nfour");
        assert!(clipped);
        let (short, clipped) = clip_lines("one\ntwo", PROMPT_LINES);
        assert_eq!(short, "one\ntwo");
        assert!(!clipped);
    }
}
