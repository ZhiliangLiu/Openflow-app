extern crate gpui_kit as gpui;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::base::ElementExt as _;
use gpui::component::tooltip::Tooltip;
use gpui::component::{Disableable, Icon, Selectable, Sizable, Size, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseMoveEvent, ParentElement as _, Pixels, RenderImage, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px, relative,
};
use theme::{AppTheme, Elevation, FocusRingPlacement, StyleTokens, TypographyRole};

use super::cache::ThumbnailPresentation;
use super::extract::ScrubFrames;
use super::frame::{MediaFit, MediaFrame, MediaItem, MediaMetadata, type_label};
use super::waveform::Waveform;
use crate::design::icons::{Concept, concept};
use crate::design::typography;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Density {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl Density {
    pub(crate) fn minimum_width(self) -> Pixels {
        match self {
            Self::Compact => px(120.),
            Self::Standard => px(180.),
            Self::Comfortable => px(260.),
        }
    }

    pub(crate) fn aspect(self) -> f32 {
        match self {
            Self::Compact => 1.,
            Self::Standard | Self::Comfortable => 4. / 3.,
        }
    }

    pub(crate) fn gap(self, theme: &AppTheme) -> Pixels {
        self.gap_for_style(&theme.style)
    }

    pub(crate) fn gap_for_style(self, style: &StyleTokens) -> Pixels {
        match self {
            Self::Compact => style.layout.grid_gutter_compact,
            Self::Standard => style.space.section_gap,
            Self::Comfortable => style.layout.grid_gutter,
        }
    }

    pub(crate) fn caption_lines(self) -> usize {
        match self {
            Self::Compact | Self::Standard => 2,
            Self::Comfortable => 3,
        }
    }
}

pub(crate) fn media_card_caption_height(
    density: Density,
    style: &StyleTokens,
    text_scale: f32,
) -> Pixels {
    let size = style.default_size;
    let gap = style.space.control_gap;
    let name = style.typography(TypographyRole::Body, size).line_height * text_scale;
    let type_size = style.typography(TypographyRole::Caption, size).line_height * text_scale;
    let extent = style.typography(TypographyRole::Metadata, size).line_height * text_scale;
    let mut height = name + type_size + gap;
    if density.caption_lines() == 3 {
        height += extent + gap;
    }
    height
}

pub(crate) fn media_card_height(
    width: Pixels,
    aspect: f32,
    density: Density,
    style: &StyleTokens,
    text_scale: f32,
) -> Pixels {
    let chrome = selection_chrome_for_style(style);
    let inset = chrome.inset();
    let inner = (width - inset - inset - chrome.stroke - chrome.stroke).max(px(0.));
    let thumbnail = inner * (1. / aspect.max(0.01));
    inset
        + inset
        + chrome.stroke
        + chrome.stroke
        + thumbnail
        + style.space.control_gap
        + media_card_caption_height(density, style, text_scale)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionChrome {
    pub gap: Pixels,
    pub stroke: Pixels,
}

impl SelectionChrome {
    pub fn inset(self) -> Pixels {
        self.gap + self.stroke
    }
}

pub(crate) fn selection_chrome(theme: &AppTheme) -> SelectionChrome {
    selection_chrome_for_style(&theme.style)
}

pub(crate) fn selection_chrome_for_style(style: &theme::StyleTokens) -> SelectionChrome {
    SelectionChrome {
        gap: style.focus_ring_width(),
        stroke: style.focus_ring_width(),
    }
}

fn secondary_copy(metadata: &MediaMetadata) -> Option<SharedString> {
    let mut parts = Vec::new();
    if let Some(bytes) = metadata.bytes {
        parts.push(crate::format::size(bytes));
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(" · ").into())
}

fn extent_copy(metadata: &MediaMetadata) -> Option<SharedString> {
    if let Some(duration) = metadata.duration {
        return Some(crate::format::media_duration(duration).into());
    }
    metadata
        .dimensions
        .map(|(width, height)| crate::format::dimensions(width, height).into())
        .or_else(|| {
            metadata.image.as_ref().map(|image| {
                let (width, height) = image.dimensions();
                crate::format::dimensions(width, height).into()
            })
        })
}

fn type_size_copy(item: &MediaItem) -> SharedString {
    let kind = type_label(item.asset_type());
    match secondary_copy(item.metadata_ref()) {
        Some(size) => rust_i18n::t!("media.grid.type_size", kind = kind, size = size)
            .into_owned()
            .into(),
        None => kind,
    }
}

type OpenHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);
type ChangeHandler = dyn Fn(&bool, &mut Window, &mut App);
type HoverHandler = dyn Fn(Option<f32>, &mut Window, &mut App);

pub(crate) fn nearest_frame(
    frames: &[(Duration, Arc<RenderImage>)],
    duration: Option<Duration>,
    fraction: f32,
) -> Option<Arc<RenderImage>> {
    let duration = duration.filter(|duration| !duration.is_zero())?;
    let target = duration.as_secs_f64() * f64::from(fraction.clamp(0., 1.));
    frames
        .iter()
        .min_by(|(left, _), (right, _)| {
            let left = (left.as_secs_f64() - target).abs();
            let right = (right.as_secs_f64() - target).abs();
            left.total_cmp(&right)
        })
        .map(|(_, image)| image.clone())
}

pub(crate) fn frame_presentation(image: &Arc<RenderImage>) -> ThumbnailPresentation {
    let size = image.size(0);
    ThumbnailPresentation::extracted(image.clone(), u32::from(size.width), u32::from(size.height))
}

#[derive(IntoElement)]
pub struct MediaCard {
    id: ElementId,
    entry: MediaItem,
    density: Density,
    selection_mode: bool,
    selected: bool,
    disabled: bool,
    presentation: Option<ThumbnailPresentation>,
    focus: Option<FocusHandle>,
    size: Option<Size>,
    raster_aspect: Option<f32>,
    poster: Option<Arc<RenderImage>>,
    duration: Option<Duration>,
    peaks: Option<Arc<[f32]>>,
    audio_progress: Option<f32>,
    hover_frames: Option<ScrubFrames>,
    hover_fraction: Option<f32>,
    on_open: Option<Rc<OpenHandler>>,
    on_change: Option<Rc<ChangeHandler>>,
    on_hover_fraction: Option<Rc<HoverHandler>>,
    on_raster_prepaint: Option<Rc<RasterPrepaintHandler>>,
}

type RasterPrepaintHandler = dyn Fn(Bounds<Pixels>, &ThumbnailPresentation, &Window, &App);

impl MediaCard {
    pub fn new(id: impl Into<ElementId>, entry: MediaItem) -> Self {
        Self {
            id: id.into(),
            entry,
            density: Density::default(),
            selection_mode: false,
            selected: false,
            disabled: false,
            presentation: None,
            focus: None,
            size: None,
            raster_aspect: None,
            poster: None,
            duration: None,
            peaks: None,
            audio_progress: None,
            hover_frames: None,
            hover_fraction: None,
            on_open: None,
            on_change: None,
            on_hover_fraction: None,
            on_raster_prepaint: None,
        }
    }

    pub fn poster(mut self, poster: Option<Arc<RenderImage>>) -> Self {
        self.poster = poster;
        self
    }

    pub fn duration(mut self, duration: Option<Duration>) -> Self {
        self.duration = duration;
        self
    }

    pub fn waveform(mut self, peaks: Option<Arc<[f32]>>, progress: Option<f32>) -> Self {
        self.peaks = peaks;
        self.audio_progress = progress;
        self
    }

    pub fn hover_frames(mut self, frames: Option<ScrubFrames>, fraction: Option<f32>) -> Self {
        self.hover_frames = frames;
        self.hover_fraction = fraction;
        self
    }

    pub fn on_hover_fraction(
        mut self,
        handler: impl Fn(Option<f32>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_fraction = Some(Rc::new(handler));
        self
    }

    pub fn density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    pub fn selection_mode(mut self, selection_mode: bool) -> Self {
        self.selection_mode = selection_mode;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn presentation(mut self, presentation: ThumbnailPresentation) -> Self {
        self.presentation = Some(presentation);
        self
    }

    pub fn focus(mut self, handle: FocusHandle) -> Self {
        self.focus = Some(handle);
        self
    }

    pub(crate) fn raster_aspect(mut self, aspect: f32) -> Self {
        self.raster_aspect = Some(aspect);
        self
    }

    pub(crate) fn on_raster_prepaint(
        mut self,
        handler: impl Fn(Bounds<Pixels>, &ThumbnailPresentation, &Window, &App) + 'static,
    ) -> Self {
        self.on_raster_prepaint = Some(Rc::new(handler));
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for MediaCard {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for MediaCard {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for MediaCard {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for MediaCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let chrome = selection_chrome(&theme);
        let size = self.size.unwrap_or(theme.style.default_size);
        let density = self.density;
        let selected = self.selected;
        let selection_mode = self.selection_mode;
        let disabled = self.disabled;
        let hover_color = theme.state_layer(theme.colors.surface.raised, theme::Interaction::Hover);
        let pressed_color =
            theme.state_layer(theme.colors.surface.raised, theme::Interaction::Pressed);
        let selected_color =
            theme.state_layer(theme.colors.surface.raised, theme::Interaction::Selected);
        let hover_border = theme.colors.border.default;
        let mut surface = div()
            .id(self.id.clone())
            .w_full()
            .min_w_0()
            .p(chrome.inset())
            .rounded(theme.style.radius.card)
            .bg(if selected {
                selected_color
            } else {
                theme.colors.surface.raised
            })
            .when(!disabled, |surface| {
                surface
                    .hover(move |style| {
                        if selected {
                            style.bg(hover_color)
                        } else {
                            style.bg(hover_color).border_color(hover_border)
                        }
                    })
                    .active(move |style| style.bg(pressed_color))
            })
            .border(chrome.stroke)
            .border_color(if selected {
                theme.colors.accent.default
            } else {
                theme.colors.accent.default.alpha(0.)
            })
            .relative()
            .when(disabled, |surface| {
                surface.opacity(theme.style.disabled_opacity())
            });
        if let Some(focus) = self.focus.clone() {
            surface = surface
                .track_focus(&focus)
                .focusable()
                .focus_visible(|style| {
                    style.shadow(
                        theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.raised),
                    )
                });
        }
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap);
        let duration = self.duration.or(self.entry.metadata_ref().duration);
        let hover_image = self.hover_fraction.and_then(|fraction| {
            self.hover_frames
                .as_ref()
                .and_then(|frames| nearest_frame(frames, duration, fraction))
        });
        let active_image = hover_image.or_else(|| self.poster.clone());
        let mut raster = MediaFrame::new(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "raster".into()),
            self.entry.source().clone(),
        )
        .asset_type(self.entry.asset_type())
        .fit(MediaFit::Cover)
        .aspect(Some(self.raster_aspect.unwrap_or_else(|| density.aspect())))
        .corner_radius((theme.style.radius.card - chrome.stroke - chrome.inset()).max(px(0.)))
        .focal(self.entry.focal_point())
        .show_state_icon(self.entry.asset_type() != app::AssetType::Audio);
        if self.entry.asset_type() != app::AssetType::Image {
            raster = raster.badge(super::frame::MediaBadge::Type(self.entry.asset_type()));
            if let (app::AssetType::Video | app::AssetType::Audio, Some(duration)) =
                (self.entry.asset_type(), duration)
            {
                raster = raster.badge(super::frame::MediaBadge::Duration(duration));
            }
        }
        let raster_presentation = active_image
            .as_ref()
            .map(frame_presentation)
            .or(self.presentation);
        if let Some(presentation) = raster_presentation.clone() {
            raster = raster.presentation(presentation);
        }
        let raster_bounds: Rc<Cell<Option<gpui::Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let hover_handler = self.on_hover_fraction.clone();
        let mut raster_wrapper = div()
            .id(ElementId::NamedChild(
                Arc::new(self.id.clone()),
                "raster-hover".into(),
            ))
            .relative()
            .w_full()
            .child(raster);
        if self.entry.asset_type() == app::AssetType::Audio {
            let peaks = self
                .peaks
                .clone()
                .unwrap_or_else(|| Arc::from(Vec::<f32>::new()));
            let play_open = self.on_open.clone();
            let play_label: SharedString = rust_i18n::t!("media.player.play").into_owned().into();
            let play = div()
                .id(ElementId::NamedChild(
                    Arc::new(self.id.clone()),
                    "play".into(),
                ))
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.style.radius.full)
                .bg(theme.colors.surface.raised)
                .text_color(theme.colors.text.primary)
                .shadow(theme.shadow(Elevation::Control))
                .when(!disabled, |button| {
                    button
                        .hover(move |style| style.bg(hover_color))
                        .active(move |style| style.bg(pressed_color))
                })
                .on_click(move |_, window, cx| {
                    if disabled {
                        return;
                    }
                    cx.stop_propagation();
                    if let Some(handler) = &play_open {
                        handler(&ClickEvent::default(), window, cx);
                    }
                })
                .aria_label(play_label)
                .child(Icon::new(concept(Concept::Run)).size(px(14.)));
            raster_wrapper = raster_wrapper.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .px(theme.style.space.control_gap)
                    .child(play)
                    .child(
                        div().flex_1().min_w_0().child(
                            Waveform::new(
                                ElementId::NamedChild(Arc::new(self.id.clone()), "waveform".into()),
                                peaks,
                            )
                            .height(px(32.))
                            .progress(self.audio_progress.unwrap_or_default()),
                        ),
                    ),
            );
        }
        if let Some(fraction) = self.hover_fraction {
            raster_wrapper = raster_wrapper.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h(px(2.))
                    .w(relative(fraction.clamp(0., 1.)))
                    .bg(theme.colors.accent.default),
            );
        }
        let bounds_for_prepaint = raster_bounds.clone();
        let bounds_for_move = raster_bounds;
        let move_handler = hover_handler.clone();
        raster_wrapper = raster_wrapper
            .on_prepaint(move |bounds, window, cx| {
                bounds_for_prepaint.set(Some(bounds));
                if let Some(handler) = self.on_raster_prepaint.as_ref()
                    && let Some(presentation) = raster_presentation.as_ref()
                    && presentation.image().is_some()
                {
                    handler(bounds, presentation, window, cx);
                }
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                let Some(bounds) = bounds_for_move.get() else {
                    return;
                };
                let width = bounds.size.width.as_f32();
                if width <= 0. {
                    return;
                }
                let offset = event.position.x.as_f32() - bounds.origin.x.as_f32();
                let fraction = ((offset / width).clamp(0., 1.) * 200.).round() / 200.;
                if let Some(handler) = &move_handler {
                    handler(Some(fraction), window, cx);
                }
            })
            .on_hover(move |hovered, window, cx| {
                if !*hovered && let Some(handler) = &hover_handler {
                    handler(None, window, cx);
                }
            });
        content = content.child(raster_wrapper);
        content = content.child(
            typography(div().min_w_0().truncate(), TypographyRole::Body, size, cx)
                .text_color(if disabled {
                    theme.colors.text.muted
                } else {
                    theme.colors.text.primary
                })
                .child(self.entry.label().clone()),
        );
        content = content.child(
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.secondary)
            .child(type_size_copy(&self.entry)),
        );
        if density == Density::Comfortable
            && let Some(extent) = extent_copy(self.entry.metadata_ref())
        {
            content = content.child(
                typography(
                    div().min_w_0().truncate(),
                    TypographyRole::Metadata,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.muted)
                .child(extent),
            );
        }
        surface = surface.child(content);
        if selection_mode || selected {
            let (background, foreground, icon) = if selected {
                (
                    theme.colors.accent.default,
                    theme.colors.text.on_accent,
                    concept(Concept::Copied),
                )
            } else {
                (
                    theme.colors.surface.raised,
                    theme.colors.text.muted,
                    concept(Concept::Unselected),
                )
            };
            let label = if selected {
                rust_i18n::t!("media.card.deselect", name = self.entry.label()).into_owned()
            } else {
                rust_i18n::t!("media.card.select", name = self.entry.label()).into_owned()
            };
            let on_change = self.on_change.clone();
            surface = surface.child(
                div()
                    .id(ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        "select".into(),
                    ))
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size(px(18.))
                    .rounded(theme.style.radius.full)
                    .bg(background)
                    .text_color(foreground)
                    .flex()
                    .items_center()
                    .justify_center()
                    .aria_label(label.clone())
                    .on_click(move |_, window, cx| {
                        if disabled {
                            return;
                        }
                        cx.stop_propagation();
                        if let Some(handler) = &on_change {
                            handler(&!selected, window, cx);
                        }
                    })
                    .child(Icon::new(icon).size(px(12.)))
                    .test_support(),
            );
        }
        let tooltip_text = tooltip_copy(&self.entry);
        if disabled {
            surface = surface.tooltip({
                let text = rust_i18n::t!("media.card.unavailable").into_owned();
                move |window, cx| Tooltip::new(text.clone()).build(window, cx)
            });
        } else if let Some(tooltip_text) = tooltip_text {
            surface = surface
                .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx));
        }
        let on_open = self.on_open.clone();
        let on_change = self.on_change.clone();
        let click_open = on_open.clone();
        let click_change = on_change.clone();
        surface
            .on_click(move |event, window, cx| {
                if disabled || matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                cx.stop_propagation();
                let modifiers = event.modifiers();
                if event.click_count() >= 2 || modifiers.shift || modifiers.secondary(cx) {
                    if let Some(handler) = &click_open {
                        handler(event, window, cx);
                    }
                } else if let Some(handler) = &click_change {
                    let next = if selection_mode { !selected } else { true };
                    handler(&next, window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if disabled || event.keystroke.modifiers.modified() {
                    return;
                }
                if event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    if let Some(handler) = &on_open {
                        handler(&ClickEvent::default(), window, cx);
                    }
                } else if event.keystroke.key == "space" {
                    cx.stop_propagation();
                    if selection_mode {
                        if let Some(handler) = &on_change {
                            handler(&!selected, window, cx);
                        }
                    } else if let Some(handler) = &on_open {
                        handler(&ClickEvent::default(), window, cx);
                    }
                }
            })
            .shadow(theme.shadow(Elevation::Node))
            .test_support()
    }
}

fn tooltip_copy(item: &MediaItem) -> Option<SharedString> {
    let mut parts = vec![
        item.label().to_string(),
        type_label(item.asset_type()).to_string(),
    ];
    if let Some(size) = secondary_copy(item.metadata_ref()) {
        parts.push(size.to_string());
    }
    if let Some(extent) = extent_copy(item.metadata_ref()) {
        parts.push(extent.to_string());
    }
    Some(parts.join("\n").into())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui::test::TestWindowExt as _;
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, px};
    use theme::{StyleTheme, ThemePreference, ThemeRegistry};

    use super::super::frame::{MediaSource, MediaState};
    use super::*;

    fn activate(window: &mut gpui::VisualTestContext) {
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
    }

    fn install_theme(cx: &mut App) {
        gpui::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn item() -> MediaItem {
        MediaItem::new(
            "card",
            "photo.png",
            app::AssetType::Image,
            MediaSource::Placeholder(MediaState::Ready),
        )
    }

    struct CardHost {
        focus: FocusHandle,
        opens: Rc<Cell<usize>>,
        changes: Rc<Cell<usize>>,
        disabled: bool,
        selection_mode: bool,
    }

    impl Render for CardHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opens = self.opens.clone();
            let changes = self.changes.clone();
            div().size(px(400.)).child(
                MediaCard::new("card", item())
                    .focus(self.focus.clone())
                    .disabled(self.disabled)
                    .selection_mode(self.selection_mode)
                    .on_open(move |_, _, _| opens.set(opens.get() + 1))
                    .on_change(move |_, _, _| changes.set(changes.get() + 1)),
            )
        }
    }

    struct SelectedCardHost {
        focus: FocusHandle,
    }

    impl Render for SelectedCardHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size(px(400.)).child(
                MediaCard::new("selected-card", item())
                    .focus(self.focus.clone())
                    .selected(true),
            )
        }
    }

    #[gpui_kit::test]
    fn card_raster_follows_the_card_inner_radius(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let theme = cx.update(|cx| {
                let mut preference = ThemePreference::default();
                preference.style = style;
                let theme = ThemeRegistry::with_builtins().resolve(&preference, None);
                theme::install(theme.clone(), cx);
                theme
            });
            let (_, window) = cx.add_window_view(|_, cx| CardHost {
                focus: cx.focus_handle().tab_stop(true),
                opens: Rc::new(Cell::new(0)),
                changes: Rc::new(Cell::new(0)),
                disabled: false,
                selection_mode: false,
            });
            activate(window);

            let scale = window.update(|window, _| window.scale_factor());
            let chrome = selection_chrome(&theme);
            let inset = (chrome.stroke + chrome.inset()).scale(scale);
            let base = theme.media_checker_base();
            let quads = window.update(|window, _| window.painted_quads());
            let card = quads
                .iter()
                .find(|quad| quad.corner_radii.top_left == theme.style.radius.card.scale(scale))
                .expect("the card surface paints");
            let inner_radius = (card.corner_radii.top_left.as_f32() - inset.as_f32()).max(0.);
            let raster = quads.iter().find(|quad| {
                quad.background == base
                    && quad.corner_radii.top_left.as_f32() == inner_radius
                    && quad.corner_radii.top_right.as_f32() == inner_radius
                    && quad.corner_radii.bottom_left.as_f32() == inner_radius
                    && quad.corner_radii.bottom_right.as_f32() == inner_radius
            });
            assert!(
                raster.is_some(),
                "{style:?}: the card raster follows the card inner edge"
            );
        }
    }

    #[gpui_kit::test]
    fn card_keyboard_opens_and_toggles_without_opening(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let opens = Rc::new(Cell::new(0));
        let changes = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, cx| CardHost {
            focus: cx.focus_handle().tab_stop(true),
            opens: opens.clone(),
            changes: changes.clone(),
            disabled: false,
            selection_mode: false,
        });
        activate(window);
        window.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
        });
        window.update(|window, cx| window.press("enter", cx));
        assert_eq!(opens.get(), 1);
        window.update(|window, cx| {
            window.press("space", cx);
        });
        assert_eq!(opens.get(), 2);
        assert_eq!(
            changes.get(),
            0,
            "space must not change selection outside selection mode"
        );
        let selection_changes = Rc::new(Cell::new(0));
        let (_, selection_window) = cx.add_window_view(|_, cx| CardHost {
            focus: cx.focus_handle().tab_stop(true),
            opens: Rc::new(Cell::new(0)),
            changes: selection_changes.clone(),
            disabled: false,
            selection_mode: true,
        });
        activate(selection_window);
        selection_window.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
        });
        selection_window.update(|window, cx| window.press("space", cx));
        assert_eq!(selection_changes.get(), 1);
        let disabled_opens = Rc::new(Cell::new(0));
        let (_, disabled_window) = cx.add_window_view(|_, cx| CardHost {
            focus: cx.focus_handle().tab_stop(true),
            opens: disabled_opens.clone(),
            changes: Rc::new(Cell::new(0)),
            disabled: true,
            selection_mode: false,
        });
        activate(disabled_window);
        disabled_window.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
        });
        disabled_window.update(|window, cx| window.press("enter", cx));
        assert_eq!(disabled_opens.get(), 0);
    }

    #[gpui_kit::test]
    fn card_check_target_toggles_without_opening(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let opens = Rc::new(Cell::new(0));
        let changes = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, cx| CardHost {
            focus: cx.focus_handle().tab_stop(true),
            opens: opens.clone(),
            changes: changes.clone(),
            disabled: false,
            selection_mode: true,
        });
        let check =
            ElementId::NamedChild(Arc::new(ElementId::Name("card".into())), "select".into());
        activate(window);
        assert!(
            window.update(|window, _| window.try_find("card").is_some()),
            "card root not observed"
        );
        window.update(|window, cx| window.click(check, cx));
        assert_eq!(changes.get(), 1);
        assert_eq!(opens.get(), 0);
    }

    #[gpui_kit::test]
    fn selected_card_shows_its_check_badge_outside_selection_mode(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, cx| CardHost {
            focus: cx.focus_handle().tab_stop(true),
            opens: Rc::new(Cell::new(0)),
            changes: Rc::new(Cell::new(0)),
            disabled: false,
            selection_mode: false,
        });
        activate(window);
        let check =
            ElementId::NamedChild(Arc::new(ElementId::Name("card".into())), "select".into());
        assert!(
            window.update(|window, _| window.try_find(check).is_none()),
            "unselected cards must not show a selection control outside selection mode"
        );
        let (_, selected_window) = cx.add_window_view(|_, cx| SelectedCardHost {
            focus: cx.focus_handle().tab_stop(true),
        });
        activate(selected_window);
        let selected_check =
            ElementId::NamedChild(Arc::new(ElementId::Name("selected-card".into())), "select".into());
        assert!(
            selected_window.update(|window, _| window.try_find(selected_check).is_some()),
            "a selected card keeps its check badge outside selection mode"
        );
    }

    #[test]
    fn hover_scrub_chooses_the_nearest_frame_and_clamps() {
        let image = || {
            Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::new(1, 1),
            )]))
        };
        let frames = vec![
            (Duration::from_secs(0), image()),
            (Duration::from_secs(5), image()),
            (Duration::from_secs(10), image()),
        ];
        let duration = Some(Duration::from_secs(10));
        let nearest = nearest_frame(&frames, duration, 0.52).expect("nearest");
        assert!(Arc::ptr_eq(&nearest, &frames[1].1));
        let first = nearest_frame(&frames, duration, -1.).expect("first");
        assert!(Arc::ptr_eq(&first, &frames[0].1));
        let last = nearest_frame(&frames, duration, 2.).expect("last");
        assert!(Arc::ptr_eq(&last, &frames[2].1));
        assert!(nearest_frame(&frames, None, 0.5).is_none());
    }

    #[test]
    fn selection_ring_excludes_raster_bounds() {
        let style = theme::StyleTokens::default();
        let chrome = selection_chrome_for_style(&style);
        assert_eq!(chrome.gap, px(2.));
        assert_eq!(chrome.stroke, px(2.));
        assert_eq!(chrome.inset(), px(4.));
        assert!(chrome.inset() > px(0.));
        assert_eq!(chrome.gap, style.focus_ring_width());
    }

    #[test]
    fn density_thresholds_are_ordered() {
        assert!(Density::Compact.minimum_width() < Density::Standard.minimum_width());
        assert!(Density::Standard.minimum_width() < Density::Comfortable.minimum_width());
    }

    #[test]
    fn card_height_reserves_the_caption_and_metadata_rows() {
        let style = theme::StyleTokens::for_style(theme::StyleTheme::Precision);
        let body = style
            .typography(TypographyRole::Body, style.default_size)
            .line_height;
        let caption = style
            .typography(TypographyRole::Caption, style.default_size)
            .line_height;
        let metadata = style
            .typography(TypographyRole::Metadata, style.default_size)
            .line_height;
        let gap = style.space.control_gap;
        assert_eq!(
            media_card_caption_height(Density::Compact, style, 1.),
            body + caption + gap
        );
        assert_eq!(
            media_card_caption_height(Density::Standard, style, 1.),
            body + caption + gap
        );
        assert_eq!(
            media_card_caption_height(Density::Comfortable, style, 1.),
            body + caption + metadata + gap + gap
        );
        let width = px(180.);
        let chrome = selection_chrome_for_style(style);
        let inset = chrome.inset();
        let aspect = 4. / 3.;
        let thumbnail = (width - inset - inset - chrome.stroke - chrome.stroke) * (1. / aspect);
        let height = media_card_height(width, aspect, Density::Standard, style, 1.);
        assert_eq!(
            height,
            inset
                + inset
                + chrome.stroke
                + chrome.stroke
                + thumbnail
                + gap
                + media_card_caption_height(Density::Standard, style, 1.)
        );
        assert!(height > thumbnail + inset + inset);
    }

    #[test]
    fn card_height_follows_the_font_scale() {
        let style = theme::StyleTokens::for_style(theme::StyleTheme::Precision);
        let body = style
            .typography(TypographyRole::Body, style.default_size)
            .line_height;
        let caption = style
            .typography(TypographyRole::Caption, style.default_size)
            .line_height;
        let gap = style.space.control_gap;
        assert_eq!(
            media_card_caption_height(Density::Standard, style, 1.25),
            body * 1.25 + caption * 1.25 + gap
        );
        let base = media_card_height(px(180.), 4. / 3., Density::Standard, style, 1.);
        let scaled = media_card_height(px(180.), 4. / 3., Density::Standard, style, 1.25);
        assert!(
            scaled > base,
            "the row height grows with the caption text under a larger font scale"
        );
    }
}
