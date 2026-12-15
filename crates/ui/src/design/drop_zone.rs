use std::path::{Path, PathBuf};
use std::rc::Rc;

use app::AssetType;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Div, ElementId, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, Stateful, StyleRefinement, Styled, Window,
    div,
};
use theme::{AppTheme, StyleTokens, TypographyRole};

type PathDropHandler = Rc<dyn Fn(&[PathBuf], &mut Window, &mut App)>;
type AssetDropBinder = Box<dyn Fn(Stateful<Div>) -> Stateful<Div>>;

const DEFAULT_ACCEPTS: [AssetType; 5] = [
    AssetType::Image,
    AssetType::Video,
    AssetType::Audio,
    AssetType::Document,
    AssetType::Model3d,
];

fn framed_min_height(style: &StyleTokens, frameless: bool) -> Option<Pixels> {
    (!frameless).then(|| style.size_metrics(Size::Medium).button_height * 3.)
}

#[derive(IntoElement)]
pub struct DropZone {
    id: ElementId,
    accepts: Vec<AssetType>,
    label: Option<SharedString>,
    on_drop_paths: Option<PathDropHandler>,
    on_skipped_paths: Option<PathDropHandler>,
    asset_binders: Vec<AssetDropBinder>,
    frameless: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DropZone {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            accepts: DEFAULT_ACCEPTS.to_vec(),
            label: None,
            on_drop_paths: None,
            on_skipped_paths: None,
            asset_binders: Vec::new(),
            frameless: false,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn frameless(mut self) -> Self {
        self.frameless = true;
        self
    }

    pub fn accepts(mut self, accepts: Vec<AssetType>) -> Self {
        self.accepts = accepts;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn on_drop_paths(
        mut self,
        handler: impl Fn(&[PathBuf], &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_drop_paths = Some(Rc::new(handler));
        self
    }

    pub fn on_skipped_paths(
        mut self,
        handler: impl Fn(&[PathBuf], &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_skipped_paths = Some(Rc::new(handler));
        self
    }

    pub fn on_drop_assets<T: 'static>(
        mut self,
        handler: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        let handler = Rc::new(handler);
        self.asset_binders.push(Box::new(move |zone| {
            let handler = handler.clone();
            zone.drag_over::<T>(|style, _, _, cx| highlight(style, cx))
                .on_drop(move |value: &T, window, cx| handler(value, window, cx))
        }));
        self
    }
}

impl Styled for DropZone {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DropZone {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for DropZone {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let border_width = style.focus_ring_width();
        let frameless = self.frameless;
        let accepts = self.accepts;
        let drop_accepts = accepts.clone();
        let on_drop_paths = self.on_drop_paths;
        let on_skipped_paths = self.on_skipped_paths;
        let has_path_handler = on_drop_paths.is_some() || on_skipped_paths.is_some();
        let label = self.label.map(|label| {
            let metrics = style.typography(TypographyRole::Caption, style.default_size);
            div()
                .text_center()
                .text_color(colors.text.secondary)
                .font_family(metrics.family)
                .text_size(metrics.size)
                .line_height(metrics.line_height)
                .font_weight(metrics.weight)
                .child(label)
        });
        let zone = div()
            .id(self.id)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w_full()
            .when_some(framed_min_height(style, frameless), |zone, height| {
                zone.min_h(height)
            })
            .gap(style.space.control_gap)
            .when(!frameless, |zone| {
                zone.p(style.space.panel_padding)
                    .bg(colors.surface.panel)
                    .border(border_width)
                    .border_dashed()
                    .border_color(colors.border.subtle)
                    .rounded(style.radius.md)
            })
            .when(has_path_handler, |zone| {
                zone.drag_over::<ExternalPaths>(move |style, paths, _, cx| {
                    if accepts_paths(paths.paths(), &accepts) {
                        highlight(style, cx)
                    } else {
                        style
                    }
                })
                .on_drop(move |paths: &ExternalPaths, window, cx| {
                    let (accepted, skipped) = partition_paths(paths.paths(), &drop_accepts);
                    if let Some(handler) = &on_drop_paths
                        && !accepted.is_empty()
                    {
                        handler(&accepted, window, cx);
                    }
                    if let Some(handler) = &on_skipped_paths
                        && !skipped.is_empty()
                    {
                        handler(&skipped, window, cx);
                    }
                })
            })
            .children(label)
            .children(self.children);
        self.asset_binders
            .into_iter()
            .fold(zone, |zone, binder| binder(zone))
            .refine_style(&self.style)
            .into_any_element()
    }
}

fn highlight(style: StyleRefinement, cx: &App) -> StyleRefinement {
    let theme = cx.global::<AppTheme>();
    style
        .border_color(theme.colors.accent.default)
        .bg(theme.colors.accent.subtle)
}

fn accepts_paths(paths: &[PathBuf], accepts: &[AssetType]) -> bool {
    paths
        .iter()
        .any(|path| accepts.contains(&asset_type_for_path(path)))
}

fn partition_paths(paths: &[PathBuf], accepts: &[AssetType]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    paths
        .iter()
        .cloned()
        .partition(|path| accepts.contains(&asset_type_for_path(path)))
}

fn asset_type_for_path(path: &Path) -> AssetType {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "heic" | "tif"
        | "tiff" => AssetType::Image,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mpeg" | "mpg" => AssetType::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "weba" | "aif" | "aiff" => {
            AssetType::Audio
        }
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz" => AssetType::Model3d,
        "md" | "txt" | "csv" | "json" | "xml" | "html" | "css" | "js" | "ts" | "pdf" => {
            AssetType::Document
        }
        _ => AssetType::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::{accepts_paths, asset_type_for_path, framed_min_height, partition_paths};
    use app::AssetType;
    use gpui_kit::component::Size;
    use std::path::{Path, PathBuf};
    use theme::{StyleTheme, StyleTokens};

    #[test]
    fn frameless_zones_do_not_reserve_the_framed_minimum_height() {
        let style = StyleTokens::for_style(StyleTheme::Precision);
        let framed = style.size_metrics(Size::Medium).button_height * 3.;
        assert_eq!(framed_min_height(style, false), Some(framed));
        assert_eq!(framed_min_height(style, true), None);
    }

    #[test]
    fn classifies_asset_types_by_extension() {
        assert_eq!(asset_type_for_path(Path::new("a.png")), AssetType::Image);
        assert_eq!(asset_type_for_path(Path::new("b.MP4")), AssetType::Video);
        assert_eq!(asset_type_for_path(Path::new("b.MPEG")), AssetType::Video);
        assert_eq!(asset_type_for_path(Path::new("c.flac")), AssetType::Audio);
        assert_eq!(asset_type_for_path(Path::new("c.AIFF")), AssetType::Audio);
        assert_eq!(asset_type_for_path(Path::new("d.glb")), AssetType::Model3d);
        assert_eq!(asset_type_for_path(Path::new("e.md")), AssetType::Document);
        assert_eq!(asset_type_for_path(Path::new("f.bin")), AssetType::Other);
    }

    #[test]
    fn unsupported_paths_do_not_highlight_and_are_reported_separately() {
        let accepts = [AssetType::Image];
        let supported = PathBuf::from("a.png");
        let unsupported = PathBuf::from("b.bin");
        assert!(accepts_paths(std::slice::from_ref(&supported), &accepts));
        assert!(!accepts_paths(std::slice::from_ref(&unsupported), &accepts));
        assert!(!accepts_paths(&[], &accepts));
        assert!(accepts_paths(
            &[supported.clone(), unsupported.clone()],
            &accepts
        ));
        let (accepted, skipped) = partition_paths(&[supported, unsupported.clone()], &accepts);
        assert_eq!(accepted, vec![PathBuf::from("a.png")]);
        assert_eq!(skipped, vec![unsupported]);
    }
}
