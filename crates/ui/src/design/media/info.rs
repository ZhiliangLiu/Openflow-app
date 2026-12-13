extern crate gpui_kit as gpui;

use std::rc::Rc;

use app::AssetType;
use gpui::component::description_list::{DescriptionItem, DescriptionList};
use gpui::component::{Sizable, Size, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use theme::{AppTheme, TypographyRole};

use super::frame::{MediaItem, MediaMetadata, MediaSource};
use crate::design::icons::{Concept, concept};
use crate::design::{IconButton, action_button, typography};

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);
type ChangeHandler = dyn Fn(&bool, &mut Window, &mut App);

const PROMPT_LINES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
struct InfoRow {
    label: &'static str,
    value: String,
}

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
    let theme = cx.global::<AppTheme>();
    let line_height = theme
        .style
        .typography(TypographyRole::Metadata, size)
        .line_height;
    typography(div(), TypographyRole::Caption, size, cx)
        .line_height(line_height)
        .text_color(theme.colors.text.secondary)
        .child(SharedString::from(text.as_ref()))
        .into_any_element()
}

fn value(text: impl AsRef<str>, size: Size, cx: &App) -> AnyElement {
    typography(
        div().min_w_0().truncate(),
        TypographyRole::Metadata,
        size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.primary)
    .child(SharedString::from(text.as_ref()))
    .into_any_element()
}

fn push_row(rows: &mut Vec<InfoRow>, label: &'static str, value: Option<String>) {
    if let Some(value) = value.filter(|text| !text.trim().is_empty()) {
        rows.push(InfoRow { label, value });
    }
}

fn image_rows(metadata: &MediaMetadata, rows: &mut Vec<InfoRow>) {
    let dimensions = metadata
        .dimensions
        .or_else(|| metadata.image.as_ref().map(|image| image.dimensions()));
    if let Some((width, height)) = dimensions {
        push_row(
            rows,
            "media.info.dimensions",
            Some(crate::format::dimensions(width, height)),
        );
    }
    push_row(
        rows,
        "media.info.format",
        metadata.format.clone().map(|format| format.to_string()),
    );
    if let Some(bytes) = metadata.bytes {
        push_row(rows, "media.grid.size", Some(crate::format::size(bytes)));
    }
    if let Some(image) = metadata.image.as_ref() {
        let color = if image.has_icc_profile() {
            rust_i18n::t!("media.info.profile").into_owned()
        } else if image.has_alpha() {
            let srgb = rust_i18n::t!("media.info.srgb");
            rust_i18n::t!("media.info.alpha", color = srgb).into_owned()
        } else {
            rust_i18n::t!("media.info.srgb").into_owned()
        };
        push_row(rows, "media.info.color", Some(color));
    }
    if let Some(modified) = metadata.modified_ms {
        push_row(
            rows,
            "media.grid.modified",
            crate::format::exact_timestamp(modified),
        );
    }
}

fn video_rows(metadata: &MediaMetadata, rows: &mut Vec<InfoRow>) {
    if let Some(duration) = metadata.duration {
        push_row(
            rows,
            "media.info.duration",
            Some(crate::format::media_duration(duration)),
        );
    }
    if let Some((width, height)) = metadata.dimensions {
        push_row(
            rows,
            "media.info.dimensions",
            Some(crate::format::dimensions(width, height)),
        );
    }
    if let Some(rate) = metadata.frame_rate {
        push_row(
            rows,
            "media.info.frame_rate",
            Some(crate::format::frame_rate(rate)),
        );
    }
    push_row(
        rows,
        "media.info.codec",
        metadata.codec.clone().map(|codec| codec.to_string()),
    );
    push_row(
        rows,
        "media.info.format",
        metadata.format.clone().map(|format| format.to_string()),
    );
    if let Some(bytes) = metadata.bytes {
        push_row(rows, "media.grid.size", Some(crate::format::size(bytes)));
    }
    if let Some(modified) = metadata.modified_ms {
        push_row(
            rows,
            "media.grid.modified",
            crate::format::exact_timestamp(modified),
        );
    }
}

fn audio_rows(metadata: &MediaMetadata, rows: &mut Vec<InfoRow>) {
    if let Some(duration) = metadata.duration {
        push_row(
            rows,
            "media.info.duration",
            Some(crate::format::media_duration(duration)),
        );
    }
    if let Some(hertz) = metadata.sample_rate {
        push_row(
            rows,
            "media.info.sample_rate",
            Some(crate::format::sample_rate(hertz)),
        );
    }
    if let Some(channels) = metadata.channels {
        push_row(
            rows,
            "media.info.channels",
            Some(crate::format::integer(channels.into())),
        );
    }
    push_row(
        rows,
        "media.info.format",
        metadata.format.clone().map(|format| format.to_string()),
    );
    if let Some(bytes) = metadata.bytes {
        push_row(rows, "media.grid.size", Some(crate::format::size(bytes)));
    }
    if let Some(modified) = metadata.modified_ms {
        push_row(
            rows,
            "media.grid.modified",
            crate::format::exact_timestamp(modified),
        );
    }
}

fn source_path(source: &MediaSource) -> Option<String> {
    match source {
        MediaSource::Asset(path) => Some(if path.as_str().is_empty() {
            "media".to_owned()
        } else {
            format!("media/{}", path.as_str())
        }),
        MediaSource::ProjectFile(path) => Some(path.as_str().to_owned()),
        MediaSource::LocalFile(path) => Some(path.to_string_lossy().into_owned()),
        MediaSource::Encoded(_) => None,
        MediaSource::Placeholder(_) => None,
    }
}

fn info_rows(item: &MediaItem) -> Vec<InfoRow> {
    let metadata = item.metadata_ref();
    let mut rows = vec![InfoRow {
        label: "media.info.filename",
        value: item.label().to_string(),
    }];
    match item.asset_type() {
        AssetType::Image => image_rows(metadata, &mut rows),
        AssetType::Video => video_rows(metadata, &mut rows),
        AssetType::Audio => audio_rows(metadata, &mut rows),
        _ => {
            if let Some(bytes) = metadata.bytes {
                push_row(
                    &mut rows,
                    "media.grid.size",
                    Some(crate::format::size(bytes)),
                );
            }
            if let Some(modified) = metadata.modified_ms {
                push_row(
                    &mut rows,
                    "media.grid.modified",
                    crate::format::exact_timestamp(modified),
                );
            }
        }
    }
    push_row(&mut rows, "media.info.path", source_path(item.source()));
    rows
}

fn row_element(row: InfoRow, id: &ElementId, size: Size, cx: &App) -> DescriptionItem {
    let item = DescriptionItem::new(label(rust_i18n::t!(row.label), size, cx));
    if row.label != "media.info.path" {
        return item.value(value(row.value, size, cx));
    }
    let path = SharedString::from(row.value);
    let tooltip = path.clone();
    let id = std::sync::Arc::new(id.clone());
    let copy = IconButton::new(
        ElementId::NamedChild(id.clone(), "copy-path".into()),
        concept(Concept::Copy),
        rust_i18n::t!("workspace.inspector.copy_path").into_owned(),
    )
    .with_size(Size::XSmall)
    .confirming(concept(Concept::Copied))
    .on_click({
        let path = path.clone();
        move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.to_string()))
    });
    item.value(
        gpui::component::h_flex()
            .min_w_0()
            .w_full()
            .gap(cx.global::<AppTheme>().style.space.control_gap)
            .child(
                div()
                    .id(ElementId::NamedChild(id, "path".into()))
                    .flex_1()
                    .min_w_0()
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
                    })
                    .child(value(path, size, cx)),
            )
            .child(copy)
            .into_any_element(),
    )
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
        let mut rows: Vec<DescriptionItem> = info_rows(&self.entry)
            .into_iter()
            .map(|row| row_element(row, self.entry.id(), size, cx))
            .collect();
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
                let copy = IconButton::new(
                    ElementId::NamedChild(
                        std::sync::Arc::new(self.entry.id().clone()),
                        "copy".into(),
                    ),
                    concept(Concept::Copy),
                    rust_i18n::t!("media.info.copy").into_owned(),
                )
                .with_size(Size::XSmall)
                .confirming(concept(Concept::Copied))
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
                        .value(value(crate::format::date_time(time, self.now_ms), size, cx)),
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
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.panel_padding)
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::PanelTitle, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(rust_i18n::t!("media.info.title").into_owned()),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(theme.style.border.width)
                            .bg(theme.colors.border.subtle),
                    ),
            )
            .child(
                DescriptionList::horizontal()
                    .columns(1)
                    .bordered(false)
                    .label_width(px(88.))
                    .with_size(size)
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::frame::MediaState;
    use super::*;

    fn item(asset_type: AssetType, source: MediaSource) -> MediaItem {
        MediaItem::new("info-item", "frame-01.png", asset_type, source)
    }

    fn labels(rows: &[InfoRow]) -> Vec<&'static str> {
        rows.iter().map(|row| row.label).collect()
    }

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

    #[test]
    fn missing_metadata_hides_rows_and_keeps_the_filename() {
        let entry = item(
            AssetType::Image,
            MediaSource::Placeholder(MediaState::Loading),
        );
        let rows = info_rows(&entry);
        assert_eq!(labels(&rows), vec!["media.info.filename"]);
        assert_eq!(rows[0].value, "frame-01.png");
    }

    #[test]
    fn other_assets_keep_common_file_rows() {
        let entry = item(
            AssetType::Document,
            MediaSource::Placeholder(MediaState::Loading),
        )
        .metadata(MediaMetadata::default().bytes(1024));
        let rows = info_rows(&entry);
        assert!(labels(&rows).contains(&"media.grid.size"));
    }

    #[test]
    fn video_rows_include_available_metadata_and_local_path() {
        let entry = item(
            AssetType::Video,
            MediaSource::LocalFile(PathBuf::from("/media/frame-01.mp4")),
        )
        .metadata(
            MediaMetadata::default()
                .duration(std::time::Duration::new(12, 0))
                .dimensions(1920, 1080)
                .frame_rate(24.)
                .codec("h264")
                .format("mp4")
                .bytes(2048),
        );
        let rows = info_rows(&entry);
        let labels = labels(&rows);
        for expected in [
            "media.info.filename",
            "media.info.duration",
            "media.info.dimensions",
            "media.info.frame_rate",
            "media.info.codec",
            "media.info.format",
            "media.grid.size",
            "media.info.path",
        ] {
            assert!(labels.contains(&expected), "missing {expected}");
        }
        assert!(!labels.contains(&"media.info.sample_rate"));
        let codec = rows
            .iter()
            .find(|row| row.label == "media.info.codec")
            .map(|row| row.value.as_str());
        assert_eq!(codec, Some("h264"));
        let path = rows
            .iter()
            .find(|row| row.label == "media.info.path")
            .map(|row| row.value.as_str());
        assert_eq!(path, Some("/media/frame-01.mp4"));
    }

    #[test]
    fn source_paths_cover_asset_project_and_local_sources() {
        let asset = app::AssetPath::parse("imports/frame.png").ok();
        assert_eq!(
            asset.map(|path| source_path(&MediaSource::Asset(path))),
            Some(Some("media/imports/frame.png".to_owned()))
        );
        let project = app::WorkspacePath::parse("project/frame.png").ok();
        assert_eq!(
            project.map(|path| source_path(&MediaSource::ProjectFile(path))),
            Some(Some("project/frame.png".to_owned()))
        );
        assert_eq!(
            source_path(&MediaSource::LocalFile(PathBuf::from("/tmp/frame.png"))),
            Some("/tmp/frame.png".to_owned())
        );
        assert_eq!(
            source_path(&MediaSource::Placeholder(MediaState::Loading)),
            None
        );
    }
}
