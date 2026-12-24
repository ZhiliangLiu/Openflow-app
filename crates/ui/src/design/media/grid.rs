extern crate gpui_kit as gpui;

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::component::{Disableable, Icon, Sizable, Size, h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ListAlignment, ListState, ParentElement as _, Pixels, RenderOnce,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _,
    UniformListScrollHandle, Window, div, list, px, uniform_list,
};
use theme::{AppTheme, FocusRingPlacement, StyleTokens, TypographyRole};

use super::cache::{DecodeTier, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest};
use super::card::{
    Density, MediaCard, media_card_caption_height, media_card_height, selection_chrome_for_style,
};
use super::extract::ExtractionService;
use super::frame::{MediaFit, MediaItem, MediaSource, type_label};
use super::playback::{PlaybackKind, PlaybackState};
use super::viewer::visible_origin;
use crate::design::icons::{Concept, concept};
use crate::design::{EmptyState, text_scale, typography};

const ROWS_TARGET_HEIGHT: f32 = 200.;
const LIST_ROW_HEIGHT: f32 = 48.;
const LIST_THUMBNAIL: f32 = 40.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaView {
    #[default]
    Grid,
    Rows,
    List,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaSortColumn {
    #[default]
    Name,
    Type,
    Extent,
    Size,
    Modified,
}

impl MediaSortColumn {
    fn label(self) -> SharedString {
        match self {
            Self::Name => rust_i18n::t!("media.grid.name"),
            Self::Type => rust_i18n::t!("media.grid.type"),
            Self::Extent => rust_i18n::t!("media.grid.extent"),
            Self::Size => rust_i18n::t!("media.grid.size"),
            Self::Modified => rust_i18n::t!("media.grid.modified"),
        }
        .into_owned()
        .into()
    }
}

pub(crate) fn container_width(measured: Pixels, window_width: Pixels) -> Pixels {
    if measured > px(0.) {
        measured
    } else {
        window_width
    }
}

pub(crate) fn column_count(available: Pixels, density: Density, gap: Pixels) -> usize {
    let available = available.max(px(0.));
    if available <= px(0.) {
        return 1;
    }
    let minimum = density.minimum_width();
    let columns = ((available + gap) / (minimum + gap)).floor();
    columns.max(1.) as usize
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JustifiedRow {
    pub start: usize,
    pub end: usize,
    pub height: f32,
    pub widths: Vec<f32>,
}

pub(crate) fn justify_rows(aspects: &[f32], available: f32, gap: f32) -> Vec<JustifiedRow> {
    let mut rows = Vec::new();
    let mut start = 0;
    if aspects.is_empty() || available <= 0. || gap < 0. {
        return rows;
    }
    while start < aspects.len() {
        let mut end = start;
        let mut sum = 0.;
        while end < aspects.len() {
            let aspect = aspects[end].max(0.01);
            let candidate_sum = sum + aspect;
            let count = end - start + 1;
            let width = available - gap * (count as f32 - 1.);
            if width <= 0. {
                break;
            }
            let height = width / candidate_sum;
            if height > ROWS_TARGET_HEIGHT {
                sum = candidate_sum;
                end += 1;
                continue;
            }
            let include_delta = (height - ROWS_TARGET_HEIGHT).abs();
            let exclude_delta = if end > start && sum > 0. {
                ((available - gap * (count as f32 - 2.)) / sum - ROWS_TARGET_HEIGHT).abs()
            } else {
                include_delta
            };
            if include_delta <= exclude_delta {
                sum = candidate_sum;
                end += 1;
            }
            break;
        }
        if end == start {
            end = (start + 1).min(aspects.len());
            sum = aspects[start].max(0.01);
        }
        let trailing = end == aspects.len();
        let count = end - start;
        let fits = if sum > 0. {
            ((available - gap * (count as f32 - 1.)) / sum).max(1.)
        } else {
            ROWS_TARGET_HEIGHT
        };
        let height = if trailing {
            fits.min(ROWS_TARGET_HEIGHT)
        } else {
            fits
        };
        let mut widths: Vec<f32> = aspects[start..end]
            .iter()
            .map(|aspect| aspect.max(0.01) * height)
            .collect();
        if !trailing {
            let used: f32 = widths.iter().sum::<f32>() + gap * (count as f32 - 1.);
            if let Some(last) = widths.last_mut() {
                *last += available - used;
            }
        }
        rows.push(JustifiedRow {
            start,
            end,
            height,
            widths,
        });
        start = end;
    }
    rows
}

pub(crate) fn range_selection(
    items: &[MediaItem],
    anchor: &ElementId,
    target: &ElementId,
) -> Vec<ElementId> {
    let anchor_index = items.iter().position(|item| item.id() == anchor);
    let target_index = items.iter().position(|item| item.id() == target);
    match (anchor_index, target_index) {
        (Some(anchor_index), Some(target_index)) => {
            let (start, end) = if anchor_index <= target_index {
                (anchor_index, target_index)
            } else {
                (target_index, anchor_index)
            };
            items[start..=end]
                .iter()
                .map(|item| item.id().clone())
                .collect()
        }
        _ => vec![target.clone()],
    }
}

pub(crate) fn row_index_at(heights: &[Pixels], offset: f32) -> usize {
    let mut top = 0.;
    for (index, height) in heights.iter().enumerate() {
        let height = height.as_f32();
        if top + height > offset {
            return index;
        }
        top += height;
    }
    heights.len().saturating_sub(1)
}

pub(crate) fn grid_row_height(
    card_width: Pixels,
    density: Density,
    style: &StyleTokens,
    text_scale: f32,
) -> Pixels {
    media_card_height(card_width, density.aspect(), density, style, text_scale)
        + density.gap_for_style(style)
}

fn rows_row_height(
    row: &JustifiedRow,
    density: Density,
    style: &StyleTokens,
    text_scale: f32,
) -> Pixels {
    let inset = selection_chrome_for_style(style).inset();
    px(row.height)
        + inset
        + inset
        + style.space.control_gap
        + media_card_caption_height(Density::Compact, style, text_scale)
        + density.gap_for_style(style)
}

fn rows_row_heights(
    rows: &[JustifiedRow],
    density: Density,
    style: &StyleTokens,
    text_scale: f32,
) -> Vec<Pixels> {
    rows.iter()
        .map(|row| rows_row_height(row, density, style, text_scale))
        .collect()
}

pub(crate) fn arrow_target(
    items: &[MediaItem],
    current: Option<&ElementId>,
    columns: usize,
    delta: isize,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let current = current
        .and_then(|id| items.iter().position(|item| item.id() == id))
        .unwrap_or(0) as isize;
    let next = (current + delta).clamp(0, items.len() as isize - 1) as usize;
    if delta.abs() == 1 && columns > 0 && next / columns != current as usize / columns {
        return None;
    }
    Some(next)
}

struct GridRaster {
    revision: u64,
    bounds: Bounds<Pixels>,
    presentation: ThumbnailPresentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GridInterestKey {
    view: MediaView,
    density: Density,
    start: usize,
    end: usize,
    prefetch_start: usize,
    prefetch_end: usize,
    scale_bits: u32,
    card_width_bits: u32,
    origin_x_bits: u32,
    origin_y_bits: u32,
    offset_y_bits: u32,
    items_len: usize,
    window_hash: u64,
}

pub struct MediaGridState {
    cache: gpui::Entity<ThumbnailCache>,
    extractor: gpui::Entity<ExtractionService>,
    hover: Option<(ElementId, f32)>,
    focus_handles: HashMap<ElementId, FocusHandle>,
    focus: Option<ElementId>,
    anchor: Option<ElementId>,
    grid_scroll: UniformListScrollHandle,
    rows_scroll: ListState,
    rows_signature: RefCell<u64>,
    list_scroll: UniformListScrollHandle,
    visible: HashMap<ElementId, Bounds<Pixels>>,
    interest_key: RefCell<Option<GridInterestKey>>,
    measured_rasters: RefCell<HashMap<ElementId, GridRaster>>,
    visible_rasters: RefCell<HashMap<ElementId, GridRaster>>,
    container_width: Pixels,
    root_focus: FocusHandle,
    _observations: Vec<gpui::Subscription>,
}

impl MediaGridState {
    pub fn new(cache: gpui::Entity<ThumbnailCache>, cx: &mut Context<Self>) -> Self {
        let app = cache.read(cx).app_handle().cloned();
        let extractor = ExtractionService::ensure(cx, app);
        let observations = vec![
            cx.observe(&cache, |_, _, cx| cx.notify()),
            cx.observe(&extractor, |_, _, cx| cx.notify()),
        ];
        Self {
            cache,
            extractor,
            hover: None,
            focus_handles: HashMap::new(),
            focus: None,
            anchor: None,
            grid_scroll: UniformListScrollHandle::new(),
            rows_scroll: ListState::new(0, ListAlignment::Top, px(0.)),
            rows_signature: RefCell::new(0),
            list_scroll: UniformListScrollHandle::new(),
            visible: HashMap::new(),
            interest_key: RefCell::default(),
            measured_rasters: RefCell::default(),
            visible_rasters: RefCell::default(),
            container_width: px(0.),
            root_focus: cx.focus_handle(),
            _observations: observations,
        }
    }

    pub(crate) fn extractor(&self) -> &gpui::Entity<ExtractionService> {
        &self.extractor
    }

    pub(crate) fn hover_fraction(&self, id: &ElementId) -> Option<f32> {
        self.hover
            .as_ref()
            .filter(|(hover, _)| hover == id)
            .map(|(_, fraction)| *fraction)
    }

    pub(crate) fn set_hover(&mut self, hover: Option<(ElementId, f32)>, cx: &mut Context<Self>) {
        if self.hover == hover {
            return;
        }
        self.hover = hover;
        cx.notify();
    }

    pub fn prepare(&mut self, items: &[MediaItem], cx: &mut Context<Self>) {
        for item in items {
            if !self.focus_handles.contains_key(item.id()) {
                self.focus_handles
                    .insert(item.id().clone(), cx.focus_handle());
            }
        }
        self.focus_handles
            .retain(|id, _| items.iter().any(|item| item.id() == id));
    }

    pub fn focus_item(&mut self, id: &ElementId, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self
            .focus_handles
            .entry(id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        handle.focus(window, cx);
        self.focus = Some(id.clone());
        cx.notify();
    }

    pub fn visible_frame(&self, id: &ElementId) -> Option<Bounds<Pixels>> {
        self.visible.get(id).copied()
    }

    pub(crate) fn visible_raster(
        &self,
        item: &MediaItem,
    ) -> Option<(Bounds<Pixels>, ThumbnailPresentation)> {
        let rasters = self.visible_rasters.borrow();
        let raster = rasters.get(item.id())?;
        if raster.revision != item.revision_tag() {
            return None;
        }
        Some((raster.bounds, raster.presentation.clone()))
    }

    fn measure_raster(
        &self,
        item: &MediaItem,
        bounds: Bounds<Pixels>,
        presentation: &ThumbnailPresentation,
        window: &Window,
    ) {
        if presentation.image().is_some() && visible_origin(bounds, window.content_mask().bounds) {
            self.measured_rasters.borrow_mut().insert(
                item.id().clone(),
                GridRaster {
                    revision: item.revision_tag(),
                    bounds,
                    presentation: presentation.clone(),
                },
            );
        }
    }

    fn publish_rasters(&self) {
        self.visible_rasters
            .replace(std::mem::take(&mut *self.measured_rasters.borrow_mut()));
    }

    pub fn source_focus(&self, id: &ElementId) -> Option<FocusHandle> {
        self.focus_handles.get(id).cloned()
    }

    pub(crate) fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }

    fn target_focus(
        &mut self,
        items: &[MediaItem],
        columns: usize,
        delta: isize,
        cx: &mut Context<Self>,
    ) -> Option<(ElementId, FocusHandle)> {
        let next = arrow_target(items, self.focus.as_ref(), columns, delta)?;
        let id = items[next].id().clone();
        let handle = self
            .focus_handles
            .entry(id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        self.focus = Some(id.clone());
        cx.notify();
        Some((id, handle))
    }
}

type OpenHandler = dyn Fn(&ElementId, &mut Window, &mut App);
type ChangeHandler = dyn Fn(&Vec<ElementId>, &mut Window, &mut App);
type SortHandler = dyn Fn(&MediaSortColumn, &mut Window, &mut App);
type ItemMapper = dyn Fn(&ElementId, AnyElement, &Window, &App) -> AnyElement;

#[derive(IntoElement)]
pub struct MediaGrid {
    id: ElementId,
    state: gpui::Entity<MediaGridState>,
    view: MediaView,
    density: Density,
    items: Arc<[MediaItem]>,
    selected_ids: Arc<[ElementId]>,
    selection_mode: bool,
    sort: Option<(MediaSortColumn, bool)>,
    disabled: bool,
    size: Option<Size>,
    on_open: Option<Rc<OpenHandler>>,
    on_change: Option<Rc<ChangeHandler>>,
    on_sort: Option<Rc<SortHandler>>,
    map_item: Option<Rc<ItemMapper>>,
}

impl MediaGrid {
    pub fn new(id: impl Into<ElementId>, state: gpui::Entity<MediaGridState>) -> Self {
        Self {
            id: id.into(),
            state,
            view: MediaView::default(),
            density: Density::default(),
            items: Arc::from(Vec::<MediaItem>::new()),
            selected_ids: Arc::from(Vec::<ElementId>::new()),
            selection_mode: false,
            sort: None,
            disabled: false,
            size: None,
            on_open: None,
            on_change: None,
            on_sort: None,
            map_item: None,
        }
    }

    pub fn view(mut self, view: MediaView) -> Self {
        self.view = view;
        self
    }

    pub fn density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    pub fn items(mut self, items: Arc<[MediaItem]>) -> Self {
        self.items = items;
        self
    }

    pub fn selected_ids(mut self, ids: Arc<[ElementId]>) -> Self {
        self.selected_ids = ids;
        self
    }

    pub fn selection_mode(mut self, selection_mode: bool) -> Self {
        self.selection_mode = selection_mode;
        self
    }

    pub(crate) fn map_item(
        mut self,
        mapper: impl Fn(&ElementId, AnyElement, &Window, &App) -> AnyElement + 'static,
    ) -> Self {
        self.map_item = Some(Rc::new(mapper));
        self
    }

    pub fn sort(mut self, column: MediaSortColumn, descending: bool) -> Self {
        self.sort = Some((column, descending));
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ElementId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&Vec<ElementId>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_sort(
        mut self,
        handler: impl Fn(&MediaSortColumn, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_sort = Some(Rc::new(handler));
        self
    }
}

impl Sizable for MediaGrid {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for MediaGrid {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for MediaGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let items = self.items.clone();
        let selected = self.selected_ids.clone();
        if items.is_empty() {
            let state = self.state;
            return v_flex()
                .on_children_prepainted(move |_, _, cx| state.read(cx).publish_rasters())
                .id(self.id.clone())
                .size_full()
                .child(
                    EmptyState::new(
                        ElementId::NamedChild(Arc::new(self.id), "empty".into()),
                        concept(Concept::AssetLibrary),
                        rust_i18n::t!("media.grid.empty").into_owned(),
                    )
                    .variant(crate::design::EmptyStateVariant::Compact),
                )
                .into_any_element();
        }
        let density = self.density;
        let selection_mode = self.selection_mode;
        let disabled = self.disabled;
        let size = self.size.unwrap_or(theme.style.default_size);
        let view = self.view;
        let open = self.on_open.clone();
        let change = self.on_change.clone();
        let clear_change = self.on_change.clone();
        let state = self.state.clone();
        let sort_changes = self.on_sort.clone();
        let container =
            container_width(state.read(cx).container_width, window.viewport_size().width);
        let viewport = container;
        let gap = density.gap(&theme);
        let columns = column_count(viewport, density, gap);
        let available = (viewport - gap * (columns.saturating_sub(1) as f32)).as_f32();
        let card_width = (available / columns as f32).max(1.);
        let aspects: Vec<f32> = if view == MediaView::Rows {
            items
                .iter()
                .map(|item| extent_aspect(item).unwrap_or(density.aspect()))
                .collect()
        } else {
            Vec::new()
        };
        let rows = if view == MediaView::Rows {
            justify_rows(&aspects, viewport.as_f32(), gap.as_f32())
        } else {
            Vec::new()
        };
        let scale = text_scale(cx);
        let row_height = grid_row_height(px(card_width), density, &theme.style, scale);
        let rows_heights = rows_row_heights(&rows, density, &theme.style, scale);
        let root_id = ElementId::NamedChild(Arc::new(self.id.clone()), "root".into());
        let focus_handle = state.read(cx).root_focus();
        let handle_for_interest = {
            let state = state.downgrade();
            let items = items.clone();
            let row_layout = rows.clone();
            let row_heights = rows_heights.clone();
            move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
                if let Some(state) = state.upgrade() {
                    state.read(cx).publish_rasters();
                }
                let Some(first) = bounds.first().copied() else {
                    return;
                };
                if first.size.width <= px(0.) || first.size.height <= px(0.) {
                    return;
                }
                let width = first.size.width;
                let width_changed = match state.read_with(cx, |state, _| state.container_width) {
                    Ok(current) => current != width,
                    Err(_) => false,
                };
                if width_changed {
                    let state = state.clone();
                    window.defer(cx, move |_, cx| {
                        if let Err(error) = state.update(cx, |state, cx| {
                            if state.container_width != width {
                                state.container_width = width;
                                cx.notify();
                            }
                        }) {
                            logging::debug!(reason = %error, "grid width update dropped");
                        }
                    });
                }
                let scale = window.scale_factor();
                let columns = match view {
                    MediaView::List => 1,
                    _ => column_count(first.size.width, density, gap).max(1),
                };
                let row_advance = match view {
                    MediaView::List => LIST_ROW_HEIGHT.max(1.),
                    MediaView::Grid => row_height.as_f32().max(1.),
                    MediaView::Rows => 1.,
                };
                let offset_y = state
                    .read_with(cx, |state, _| match view {
                        MediaView::List => state.list_scroll.0.borrow().base_handle.offset().y,
                        MediaView::Grid => state.grid_scroll.0.borrow().base_handle.offset().y,
                        MediaView::Rows => state.rows_scroll.scroll_px_offset_for_scrollbar().y,
                    })
                    .map(|offset| (-offset).max(px(0.)))
                    .unwrap_or(px(0.))
                    .as_f32();
                let first_row = match view {
                    MediaView::Rows => row_index_at(&row_heights, offset_y),
                    _ => (offset_y.max(0.) / row_advance).floor() as usize,
                };
                let rendered_rows = match view {
                    MediaView::List | MediaView::Grid => {
                        (first.size.height.as_f32() / row_advance).ceil().max(1.) as usize + 1
                    }
                    MediaView::Rows => {
                        let start = first_row.min(row_heights.len());
                        row_index_at(&row_heights[start..], first.size.height.as_f32())
                            .saturating_add(1)
                    }
                };
                let (start, end) = match view {
                    MediaView::Rows => {
                        let start = row_layout.get(first_row).map(|row| row.start).unwrap_or(0);
                        let end = row_layout
                            .get(first_row.saturating_add(rendered_rows).saturating_sub(1))
                            .map(|row| row.end)
                            .unwrap_or(items.len());
                        (start.min(items.len()), end.min(items.len()))
                    }
                    MediaView::List => (
                        first_row.min(items.len()),
                        first_row.saturating_add(rendered_rows).min(items.len()),
                    ),
                    MediaView::Grid => {
                        let start = first_row.saturating_mul(columns).min(items.len());
                        let end = first_row
                            .saturating_add(rendered_rows)
                            .saturating_mul(columns)
                            .min(items.len());
                        (start, end.max(start))
                    }
                };
                let span = end.saturating_sub(start).max(1);
                let prefetch_start = start.saturating_sub(span);
                let prefetch_end = end.saturating_add(span).min(items.len());
                let mut window_hasher = DefaultHasher::new();
                for item in &items[prefetch_start..prefetch_end] {
                    item.id().hash(&mut window_hasher);
                    item.revision_tag().hash(&mut window_hasher);
                    std::mem::discriminant(&item.asset_type()).hash(&mut window_hasher);
                    match item.source() {
                        MediaSource::Asset(path) => {
                            0u8.hash(&mut window_hasher);
                            path.hash(&mut window_hasher);
                        }
                        MediaSource::ProjectFile(path) => {
                            1u8.hash(&mut window_hasher);
                            path.hash(&mut window_hasher);
                        }
                        MediaSource::LocalFile(path) => {
                            2u8.hash(&mut window_hasher);
                            path.hash(&mut window_hasher);
                        }
                        MediaSource::Encoded(bytes) => {
                            3u8.hash(&mut window_hasher);
                            bytes.as_ptr().hash(&mut window_hasher);
                            bytes.len().hash(&mut window_hasher);
                        }
                        MediaSource::Placeholder(state) => {
                            4u8.hash(&mut window_hasher);
                            std::mem::discriminant(state).hash(&mut window_hasher);
                        }
                    }
                }
                let interest_key = GridInterestKey {
                    view,
                    density,
                    start,
                    end,
                    prefetch_start,
                    prefetch_end,
                    scale_bits: scale.to_bits(),
                    card_width_bits: card_width.to_bits(),
                    origin_x_bits: first.origin.x.as_f32().to_bits(),
                    origin_y_bits: first.origin.y.as_f32().to_bits(),
                    offset_y_bits: offset_y.to_bits(),
                    items_len: items.len(),
                    window_hash: window_hasher.finish(),
                };
                let interest_unchanged = state
                    .read_with(cx, |state, _| {
                        let mut current = state.interest_key.borrow_mut();
                        if current.as_ref() == Some(&interest_key) {
                            true
                        } else {
                            *current = Some(interest_key);
                            false
                        }
                    })
                    .unwrap_or(false);
                if interest_unchanged {
                    return;
                }
                let request_for = |item: &MediaItem| {
                    ThumbnailRequest::new(
                        item.clone(),
                        gpui::Size {
                            width: px(card_width),
                            height: px(card_width / density.aspect()),
                        },
                        scale,
                        MediaFit::Cover,
                        DecodeTier::Thumbnail,
                    )
                };
                let requests: Vec<ThumbnailRequest> =
                    items[start..end].iter().map(request_for).collect();
                let prefetch: Vec<ThumbnailRequest> = items[prefetch_start..start]
                    .iter()
                    .chain(items[end..prefetch_end].iter())
                    .map(request_for)
                    .collect();
                let mut visible: Vec<(ElementId, Bounds<Pixels>)> = Vec::new();
                let mut row_top = match view {
                    MediaView::Rows => {
                        let prefix: f32 = row_heights
                            .iter()
                            .take(first_row)
                            .map(|height| height.as_f32())
                            .sum();
                        first.origin.y + px(prefix - offset_y)
                    }
                    MediaView::Grid | MediaView::List => {
                        first.origin.y + px(first_row as f32 * row_advance - offset_y)
                    }
                };
                for row_offset in 0..rendered_rows {
                    let row_index = first_row + row_offset;
                    let row_items: Vec<MediaItem> = match view {
                        MediaView::Grid => items
                            .iter()
                            .skip(row_index.saturating_mul(columns))
                            .take(columns)
                            .cloned()
                            .collect(),
                        MediaView::Rows => row_layout
                            .get(row_index)
                            .and_then(|row| items.get(row.start..row.end))
                            .map(<[MediaItem]>::to_vec)
                            .unwrap_or_default(),
                        MediaView::List => items.get(row_index).cloned().into_iter().collect(),
                    };
                    if row_items.is_empty() {
                        break;
                    }
                    let current_row_height = match view {
                        MediaView::Rows => row_heights.get(row_index).copied().unwrap_or(px(0.)),
                        MediaView::Grid => row_height,
                        MediaView::List => px(LIST_ROW_HEIGHT),
                    };
                    let count = row_items.len();
                    let widths: Vec<f32> = match view {
                        MediaView::Grid => vec![card_width; row_items.len()],
                        MediaView::Rows => row_layout
                            .get(row_index)
                            .map(|row| row.widths.clone())
                            .unwrap_or_default(),
                        MediaView::List => vec![first.size.width.as_f32()],
                    };
                    let mut x = first.origin.x;
                    for (index, (item, width)) in row_items.into_iter().zip(widths).enumerate() {
                        let origin = gpui::Point { x, y: row_top };
                        x += px(width);
                        if index + 1 < count {
                            x += gap;
                        }
                        visible.push((
                            item.id().clone(),
                            Bounds {
                                origin,
                                size: gpui::Size {
                                    width: px(width),
                                    height: current_row_height,
                                },
                            },
                        ));
                    }
                    row_top += current_row_height;
                }
                let ids: Vec<ElementId> = items.iter().map(|item| item.id().clone()).collect();
                let extraction_items: Vec<MediaItem> = requests
                    .iter()
                    .chain(prefetch.iter())
                    .map(|request| request.item.clone())
                    .collect();
                let active_ids: Vec<ElementId> = extraction_items
                    .iter()
                    .map(|item| item.id().clone())
                    .collect();
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    let result = state.update(cx, |state, cx| {
                        state.visible = visible.iter().cloned().collect();
                        state.anchor = state.anchor.clone().filter(|id| ids.contains(id));
                        state.focus = state.focus.clone().filter(|id| ids.contains(id));
                        let cache = state.cache.clone();
                        cache.update(cx, |cache, cx| {
                            cache.replace_interest(requests.clone(), prefetch.clone(), window, cx);
                        });
                        let extractor = state.extractor.clone();
                        extractor.update(cx, |extractor, cx| {
                            extractor.set_active("media-grid", active_ids, cx);
                            extractor.request_items(&extraction_items, cx);
                        });
                    });
                    if let Err(error) = result {
                        logging::debug!(reason = %error, "grid interest update dropped");
                    }
                });
            }
        };
        let root = div()
            .on_children_prepainted(handle_for_interest)
            .id(root_id)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&focus_handle)
            .focusable()
            .focus_visible(|style| {
                style.shadow(
                    theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.canvas),
                )
            })
            .on_click(move |_, window, cx| {
                if disabled {
                    return;
                }
                if let Some(handler) = &clear_change {
                    handler(&Vec::new(), window, cx);
                }
            })
            .on_key_down({
                let state = self.state.clone();
                let items = self.items.clone();
                let selected = self.selected_ids.clone();
                let rows_layout = rows.clone();
                let open = self.on_open.clone();
                let change = self.on_change.clone();
                move |event: &KeyDownEvent, window, cx| {
                    if disabled {
                        return;
                    }
                    let navigation_columns = match view {
                        MediaView::Grid => columns,
                        MediaView::Rows | MediaView::List => 1,
                    };
                    let key = event.keystroke.key.as_str();
                    if key == "a" && event.keystroke.modifiers.secondary(cx) {
                        let ids: Vec<ElementId> =
                            items.iter().map(|item| item.id().clone()).collect();
                        if let Some(handler) = &change {
                            handler(&ids, window, cx);
                        }
                        return;
                    }
                    if key == "enter" {
                        if let Some(id) = state
                            .read(cx)
                            .focus
                            .clone()
                            .or_else(|| items.first().map(|item| item.id().clone()))
                            && let Some(handler) = &open
                        {
                            handler(&id, window, cx);
                        }
                    } else if key == "space" {
                        if let Some(id) = state
                            .read(cx)
                            .focus
                            .clone()
                            .or_else(|| items.first().map(|item| item.id().clone()))
                        {
                            if selection_mode {
                                if let Some(handler) = &change {
                                    handler(&toggle(&selected, &id), window, cx);
                                }
                            } else if let Some(handler) = &open {
                                handler(&id, window, cx);
                            }
                        }
                    } else if key == "escape" {
                        if let Some(handler) = &change {
                            handler(&Vec::new(), window, cx);
                        }
                    } else if let Some(delta) = match key {
                        "left" => Some(-1),
                        "right" => Some(1),
                        "up" => Some(-(navigation_columns as isize)),
                        "down" => Some(navigation_columns as isize),
                        _ => None,
                    } {
                        let anchor_before = state.read(cx).anchor.clone();
                        let focus_before = state.read(cx).focus.clone();
                        let moved = state.update(cx, |state, cx| {
                            state.target_focus(&items, navigation_columns, delta, cx)
                        });
                        if let Some((id, handle)) = moved {
                            handle.focus(window, cx);
                            let extending = event.keystroke.modifiers.shift;
                            let anchor = if extending {
                                anchor_before.or(focus_before).unwrap_or_else(|| id.clone())
                            } else {
                                id.clone()
                            };
                            let selection = if extending {
                                range_selection(&items, &anchor, &id)
                            } else {
                                vec![id.clone()]
                            };
                            state.update(cx, |state, _| {
                                state.anchor = Some(anchor);
                            });
                            if let Some(handler) = &change {
                                handler(&selection, window, cx);
                            }
                            let index = items.iter().position(|item| item.id() == &id).unwrap_or(0);
                            state.update(cx, |state, _| match view {
                                MediaView::Grid => state.grid_scroll.scroll_to_item(
                                    index / columns.max(1),
                                    ScrollStrategy::Nearest,
                                ),
                                MediaView::Rows => {
                                    let row = rows_layout
                                        .iter()
                                        .position(|row| index >= row.start && index < row.end)
                                        .unwrap_or(0);
                                    state.rows_scroll.scroll_to_reveal_item(row);
                                }
                                MediaView::List => state
                                    .list_scroll
                                    .scroll_to_item(index, ScrollStrategy::Nearest),
                            });
                        }
                    }
                }
            });
        let map_item = move |id: &ElementId, item, window: &Window, cx: &App| {
            if let Some(mapper) = &self.map_item {
                mapper(id, item, window, cx)
            } else {
                item
            }
        };
        match view {
            MediaView::Grid => {
                let rows_count = items.len().div_ceil(columns);
                let state_for_render = self.state.clone();
                let items_for_render = items.clone();
                let selected_for_render = selected.clone();
                let open = open.clone();
                let change = change.clone();
                let list_id = ElementId::NamedChild(Arc::new(self.id.clone()), "grid".into());
                let scroll = state.read(cx).grid_scroll.clone();
                root.child(
                    uniform_list(
                        list_id,
                        rows_count,
                        move |range: Range<usize>, window, cx| {
                            let mut rendered = Vec::new();
                            for row in range {
                                let start = row * columns;
                                let end = ((row + 1) * columns).min(items_for_render.len());
                                let row_element = h_flex()
                                    .w_full()
                                    .h(row_height)
                                    .items_start()
                                    .gap(gap)
                                    .children(items_for_render[start..end].iter().map(|item| {
                                        let card = grid_card(
                                            item,
                                            &items_for_render,
                                            density,
                                            density.aspect(),
                                            px(card_width),
                                            selection_mode,
                                            disabled,
                                            selected_for_render.contains(item.id()),
                                            &selected_for_render,
                                            &state_for_render,
                                            &open,
                                            &change,
                                            window,
                                            cx,
                                        );
                                        gpui::div()
                                            .w(px(card_width))
                                            .flex_shrink_0()
                                            .min_w_0()
                                            .child(map_item(item.id(), card, window, cx))
                                    }));
                                rendered.push(row_element.into_any_element());
                            }
                            rendered
                        },
                    )
                    .track_scroll(&scroll)
                    .flex_1()
                    .min_h_0(),
                )
                .into_any_element()
            }
            MediaView::Rows => {
                let row_state = state.read(cx).rows_scroll.clone();
                let known_rows = row_state.item_count();
                let row_count = rows.len();
                let mut hasher = DefaultHasher::new();
                row_count.hash(&mut hasher);
                for row in rows.iter() {
                    row.start.hash(&mut hasher);
                    row.end.hash(&mut hasher);
                    row.height.to_bits().hash(&mut hasher);
                }
                let signature = hasher.finish();
                let signature_changed = *state.read(cx).rows_signature.borrow() != signature;
                if known_rows != row_count || signature_changed {
                    let row_state_for_defer = row_state.clone();
                    let state_for_defer = state.downgrade();
                    window.defer(cx, move |_, cx| {
                        let current = row_state_for_defer.item_count();
                        let should_splice = current != row_count
                            || state_for_defer.upgrade().is_some_and(|state| {
                                *state.read(cx).rows_signature.borrow() != signature
                            });
                        if should_splice {
                            row_state_for_defer.splice(0..current, row_count);
                            if let Some(state) = state_for_defer.upgrade() {
                                state.update(cx, |state, cx| {
                                    *state.rows_signature.borrow_mut() = signature;
                                    cx.notify();
                                });
                            }
                        }
                    });
                }
                let items_for_render = items.clone();
                let row_descriptors = rows.clone();
                let row_heights_for_render = rows_heights.clone();
                let state_for_render = state.clone();
                let selected_for_render = selected.clone();
                let open = open.clone();
                let change = change.clone();
                root.child(list(row_state, move |index, window, cx| {
                    let Some(row) = row_descriptors.get(index) else {
                        return gpui::div().into_any_element();
                    };
                    let row_height = row_heights_for_render
                        .get(index)
                        .copied()
                        .unwrap_or_else(|| px(row.height));
                    h_flex()
                        .w_full()
                        .gap(gap)
                        .h(row_height)
                        .items_start()
                        .children(row.widths.iter().enumerate().filter_map(|(offset, width)| {
                            items_for_render.get(row.start + offset).map(|item| {
                                let card = grid_card(
                                    item,
                                    &items_for_render,
                                    Density::Compact,
                                    extent_aspect(item).unwrap_or_else(|| density.aspect()),
                                    px(*width),
                                    selection_mode,
                                    disabled,
                                    selected_for_render.contains(item.id()),
                                    &selected_for_render,
                                    &state_for_render,
                                    &open,
                                    &change,
                                    window,
                                    cx,
                                );
                                gpui::div()
                                    .w(px(*width))
                                    .h_full()
                                    .child(map_item(item.id(), card, window, cx))
                                    .into_any_element()
                            })
                        }))
                        .into_any_element()
                }))
                .flex_1()
                .min_h_0()
                .into_any_element()
            }
            MediaView::List => {
                let state_for_render = state.clone();
                let items_for_render = items.clone();
                let selected_for_render = selected.clone();
                let open = open.clone();
                let change = change.clone();
                let sort_column = self.sort.map(|(column, _)| column);
                let sort_descending = self.sort.is_some_and(|(_, descending)| descending);
                let list_id = ElementId::NamedChild(Arc::new(self.id.clone()), "list".into());
                let scroll = state.read(cx).list_scroll.clone();
                root.child(
                    v_flex()
                        .size_full()
                        .child(list_header(
                            &self.id,
                            &theme,
                            density,
                            sort_column,
                            sort_descending,
                            sort_changes,
                            cx,
                        ))
                        .child(
                            uniform_list(
                                list_id,
                                items_for_render.len(),
                                move |range: Range<usize>, window, cx| {
                                    range
                                        .filter_map(|index| {
                                            items_for_render.get(index).map(|item| {
                                                let row = list_row(
                                                    item,
                                                    &items_for_render,
                                                    density,
                                                    size,
                                                    selection_mode,
                                                    disabled,
                                                    selected_for_render.contains(item.id()),
                                                    &selected_for_render,
                                                    &state_for_render,
                                                    &open,
                                                    &change,
                                                    window,
                                                    cx,
                                                );
                                                map_item(item.id(), row, window, cx)
                                            })
                                        })
                                        .collect()
                                },
                            )
                            .track_scroll(&scroll)
                            .flex_1()
                            .min_h_0(),
                        ),
                )
                .into_any_element()
            }
        }
    }
}

fn grid_card_preview_size(width: Pixels, aspect: f32) -> gpui::Size<Pixels> {
    let width = width.max(px(1.));
    gpui::Size {
        width,
        height: px(width.as_f32() / aspect.max(0.01)),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card construction threads the grid's handlers and layout state through one call."
)]
fn grid_card(
    item: &MediaItem,
    items: &Arc<[MediaItem]>,
    density: Density,
    raster_aspect: f32,
    raster_width: Pixels,
    selection_mode: bool,
    disabled: bool,
    selected: bool,
    selected_ids: &Arc<[ElementId]>,
    state: &gpui::Entity<MediaGridState>,
    open: &Option<Rc<OpenHandler>>,
    change: &Option<Rc<ChangeHandler>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let request = ThumbnailRequest::new(
        item.clone(),
        grid_card_preview_size(raster_width, raster_aspect),
        window.scale_factor(),
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    );
    let presentation = state.read(cx).cache.read(cx).presentation(&request);
    let focus = state.read(cx).source_focus(item.id());
    let extractor = state.read(cx).extractor().clone();
    let (poster, duration, frames, peaks, hover_fraction) = {
        let service = extractor.read(cx);
        (
            service.poster(item),
            service.duration(item),
            service.frames(item),
            service.peaks(item),
            state.read(cx).hover_fraction(item.id()),
        )
    };
    let audio_progress = item_audio_progress(item, cx);
    let hover_state = state.clone();
    let hover_extractor = extractor.clone();
    let hover_item = item.clone();
    let hover_id = item.id().clone();
    let mut card = MediaCard::new(item.id().clone(), item.clone())
        .density(density)
        .raster_aspect(raster_aspect)
        .selection_mode(selection_mode)
        .selected(selected)
        .disabled(disabled)
        .presentation(presentation)
        .poster(poster)
        .duration(duration)
        .waveform(peaks, audio_progress)
        .hover_frames(frames, hover_fraction)
        .on_raster_prepaint({
            let state = state.clone();
            let item = item.clone();
            move |bounds, presentation, window, cx| {
                state
                    .read(cx)
                    .measure_raster(&item, bounds, presentation, window);
            }
        })
        .when(item.asset_type() == app::AssetType::Video, |card| {
            card.on_hover_fraction(move |fraction, _, cx| {
                if fraction.is_some() {
                    hover_extractor.update(cx, |service, cx| {
                        service.request_frames(hover_item.clone(), cx)
                    });
                }
                let hover = fraction.map(|fraction| (hover_id.clone(), fraction));
                hover_state.update(cx, |state, cx| state.set_hover(hover, cx));
            })
        })
        .on_open({
            let id = item.id().clone();
            let items = Arc::clone(items);
            let state = state.clone();
            let open = open.clone();
            let change = change.clone();
            let selected_ids = selected_ids.clone();
            move |event, window, cx| {
                let modifiers = event.modifiers();
                if matches!(event, ClickEvent::Keyboard(_)) {
                    if let Some(handler) = &open {
                        handler(&id, window, cx);
                    }
                    return;
                }
                if modifiers.shift {
                    if let Some(handler) = &change {
                        let anchor = state.read(cx).anchor.clone().unwrap_or_else(|| id.clone());
                        let selection = range_selection(&items, &anchor, &id);
                        let target = &mut *window;
                        let focus_id = id.clone();
                        state.update(cx, move |state, cx| {
                            state.anchor = Some(focus_id.clone());
                            state.focus_item(&focus_id, target, cx);
                        });
                        handler(&selection, window, cx);
                    }
                } else if modifiers.secondary(cx) || selection_mode {
                    if let Some(handler) = &change {
                        let selection = toggle(&selected_ids, &id);
                        let target = &mut *window;
                        let focus_id = id.clone();
                        state.update(cx, move |state, cx| {
                            state.anchor = Some(focus_id.clone());
                            state.focus_item(&focus_id, target, cx);
                        });
                        handler(&selection, window, cx);
                    }
                } else if let Some(handler) = &open {
                    handler(&id, window, cx);
                }
            }
        })
        .on_change({
            let id = item.id().clone();
            let state = state.clone();
            let change = change.clone();
            let selected_ids = selected_ids.clone();
            move |next, window, cx| {
                let selection = if selection_mode {
                    if *next {
                        toggle(&selected_ids, &id)
                    } else {
                        remove(&selected_ids, &id)
                    }
                } else if *next {
                    vec![id.clone()]
                } else {
                    Vec::new()
                };
                let target = &mut *window;
                let focus_id = id.clone();
                state.update(cx, move |state, cx| {
                    state.anchor = Some(focus_id.clone());
                    state.focus_item(&focus_id, target, cx);
                });
                if let Some(handler) = &change {
                    handler(&selection, window, cx);
                }
            }
        });
    if let Some(focus) = focus {
        card = card.focus(focus);
    }
    card.into_any_element()
}

fn source_matches_path(
    source: &super::frame::MediaSource,
    playing_path: &Path,
    playing_label: &SharedString,
    item_label: &SharedString,
) -> bool {
    match source {
        super::frame::MediaSource::LocalFile(path) => path == playing_path,
        super::frame::MediaSource::Asset(path) => {
            !path.as_str().is_empty() && playing_path.ends_with(path.as_str())
        }
        super::frame::MediaSource::ProjectFile(path) => {
            !path.as_str().is_empty() && playing_path.ends_with(path.as_str())
        }
        super::frame::MediaSource::Encoded(_) | super::frame::MediaSource::Placeholder(_) => {
            playing_label == item_label
        }
    }
}

fn item_audio_progress(item: &MediaItem, cx: &App) -> Option<f32> {
    if item.asset_type() != app::AssetType::Audio {
        return None;
    }
    let (path, label, snapshot) = PlaybackState::current_source_snapshot(cx, PlaybackKind::Audio)?;
    if !source_matches_path(item.source(), &path, &label, item.label())
        || !matches!(
            snapshot.status,
            app::playback::PlaybackStatus::Playing
                | app::playback::PlaybackStatus::Paused
                | app::playback::PlaybackStatus::Ended
        )
    {
        return None;
    }
    let duration = snapshot
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.duration)
        .filter(|duration| !duration.is_zero())?;
    Some((snapshot.position.as_secs_f64() / duration.as_secs_f64()) as f32)
}

fn toggle(selected: &[ElementId], id: &ElementId) -> Vec<ElementId> {
    if selected.contains(id) {
        remove(selected, id)
    } else {
        let mut ids = selected.to_vec();
        ids.push(id.clone());
        ids
    }
}

fn remove(selected: &[ElementId], id: &ElementId) -> Vec<ElementId> {
    selected
        .iter()
        .filter(|existing| *existing != id)
        .cloned()
        .collect()
}

fn extent_aspect(item: &MediaItem) -> Option<f32> {
    item.metadata_ref()
        .dimensions
        .map(|(width, height)| width as f32 / height as f32)
        .filter(|aspect| aspect.is_finite() && *aspect > 0.)
}

fn sort_column_key(column: MediaSortColumn) -> &'static str {
    match column {
        MediaSortColumn::Name => "name",
        MediaSortColumn::Type => "type",
        MediaSortColumn::Extent => "extent",
        MediaSortColumn::Size => "size",
        MediaSortColumn::Modified => "modified",
    }
}

fn list_header(
    grid_id: &ElementId,
    theme: &AppTheme,
    density: Density,
    sort: Option<MediaSortColumn>,
    descending: bool,
    on_sort: Option<Rc<SortHandler>>,
    cx: &App,
) -> AnyElement {
    use MediaSortColumn as Column;
    let columns: Vec<Column> = if density == Density::Compact {
        vec![Column::Name, Column::Type, Column::Size]
    } else {
        vec![
            Column::Name,
            Column::Type,
            Column::Extent,
            Column::Size,
            Column::Modified,
        ]
    };
    let row_height = theme
        .style
        .size_metrics(theme.style.default_size)
        .list_row_height;
    h_flex()
        .w_full()
        .h(row_height)
        .px(theme.style.space.control_gap)
        .items_center()
        .border_b(theme.style.border.divider_width)
        .border_color(theme.colors.border.subtle)
        .children(columns.into_iter().map(|column| {
            let handler = on_sort.clone();
            let active = sort == Some(column);
            let text_color = if active {
                theme.colors.text.primary
            } else {
                theme.colors.text.secondary
            };
            let text = typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                .text_color(text_color)
                .child(column.label());
            let direction = active.then(|| {
                Icon::new(if descending {
                    concept(Concept::Collapse)
                } else {
                    concept(Concept::SortAscending)
                })
                .xsmall()
                .text_color(theme.colors.text.secondary)
            });
            h_flex()
                .id(ElementId::NamedChild(
                    Arc::new(grid_id.clone()),
                    format!("header-{}", sort_column_key(column)).into(),
                ))
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(handler) = &handler {
                        handler(&column, window, cx);
                    }
                })
                .child(text)
                .children(direction)
        }))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "List row construction threads the grid's handlers and layout state through one call."
)]
fn list_row(
    item: &MediaItem,
    items: &Arc<[MediaItem]>,
    density: Density,
    size: Size,
    selection_mode: bool,
    disabled: bool,
    selected: bool,
    selected_ids: &Arc<[ElementId]>,
    state: &gpui::Entity<MediaGridState>,
    open: &Option<Rc<OpenHandler>>,
    change: &Option<Rc<ChangeHandler>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let request = ThumbnailRequest::new(
        item.clone(),
        gpui::Size {
            width: px(LIST_THUMBNAIL),
            height: px(LIST_THUMBNAIL),
        },
        window.scale_factor(),
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    );
    let presentation = state.read(cx).cache.read(cx).presentation(&request);
    let theme = cx.global::<AppTheme>();
    let mut thumbnail = super::frame::MediaFrame::new(
        ElementId::NamedChild(Arc::new(item.id().clone()), "list-raster".into()),
        item.source().clone(),
    )
    .asset_type(item.asset_type())
    .fit(MediaFit::Cover)
    .aspect(Some(1.))
    .presentation(presentation.clone())
    .paint_size(Some(gpui::Size {
        width: px(LIST_THUMBNAIL),
        height: px(LIST_THUMBNAIL),
    }));
    thumbnail = thumbnail.filmstrip(true);
    let id = item.id().clone();
    let focus = state.read(cx).source_focus(item.id());
    let row_state = state.clone();
    let items = Arc::clone(items);
    let open = open.clone();
    let change = change.clone();
    let selected_ids = selected_ids.clone();
    let base_color = if selected {
        theme.state_layer(theme.colors.surface.raised, theme::Interaction::Selected)
    } else {
        theme.colors.surface.raised
    };
    let hover_color = theme.state_layer(theme.colors.surface.raised, theme::Interaction::Hover);
    let raster_state = state.clone();
    let raster_item = item.clone();
    h_flex()
        .on_children_prepainted(move |bounds, window, cx| {
            if let Some(bounds) = bounds.first() {
                raster_state
                    .read(cx)
                    .measure_raster(&raster_item, *bounds, &presentation, window);
            }
        })
        .id(ElementId::NamedChild(
            Arc::new(item.id().clone()),
            "row".into(),
        ))
        .w_full()
        .h(px(LIST_ROW_HEIGHT))
        .px(theme.style.space.control_gap)
        .gap(theme.style.space.control_gap)
        .items_center()
        .bg(base_color)
        .when(!disabled, move |row| {
            row.hover(move |style| style.bg(hover_color))
        })
        .when(disabled, |row| row.opacity(theme.style.disabled_opacity()))
        .when_some(focus, |row, focus| {
            let ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.canvas);
            row.track_focus(&focus)
                .focusable()
                .focus_visible(move |style| style.shadow(ring))
        })
        .on_click({
            let id = id.clone();
            let items = items.clone();
            let row_state = row_state.clone();
            let selected_ids = selected_ids.clone();
            move |event, window, cx| {
                if disabled {
                    return;
                }
                cx.stop_propagation();
                let shifted = event.modifiers().shift;
                let anchor = row_state.read(cx).anchor.clone();
                {
                    let target = &mut *window;
                    row_state.update(cx, |state, cx| {
                        if !shifted {
                            state.anchor = Some(id.clone());
                        }
                        state.focus_item(&id, target, cx);
                    });
                }
                if shifted {
                    if let Some(handler) = &change {
                        let anchor = anchor.unwrap_or_else(|| id.clone());
                        handler(&range_selection(&items, &anchor, &id), window, cx);
                    }
                } else if event.modifiers().secondary(cx) || selection_mode {
                    if let Some(handler) = &change {
                        handler(&toggle(&selected_ids, &id), window, cx);
                    }
                } else if let Some(handler) = &open {
                    handler(&id, window, cx);
                }
            }
        })
        .child(thumbnail)
        .child(
            typography(
                div().flex_1().min_w_0().truncate(),
                TypographyRole::Body,
                size,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(item.label().clone()),
        )
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(type_label(item.asset_type())),
        )
        .when(density != Density::Compact, |row| {
            row.child(
                typography(div(), TypographyRole::Metadata, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(extent_label(item)),
            )
        })
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(size_label(item)),
        )
        .when(density != Density::Compact, |row| {
            row.child(
                typography(div(), TypographyRole::Metadata, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(modified_label(item)),
            )
        })
        .into_any_element()
}

fn extent_label(item: &MediaItem) -> SharedString {
    let metadata = item.metadata_ref();
    if let Some(duration) = metadata.duration {
        return crate::format::media_duration(duration).into();
    }
    metadata
        .dimensions
        .map(|(width, height)| crate::format::dimensions(width, height).into())
        .unwrap_or_else(|| "—".into())
}

fn size_label(item: &MediaItem) -> SharedString {
    item.metadata_ref()
        .bytes
        .map(|bytes| crate::format::size(bytes).into())
        .unwrap_or_else(|| "—".into())
}

fn modified_label(item: &MediaItem) -> SharedString {
    item.metadata_ref()
        .modified_ms
        .and_then(crate::format::exact_timestamp)
        .map(SharedString::from)
        .unwrap_or_else(|| "—".into())
}

#[cfg(test)]
pub(crate) fn sorted_ids(items: &[MediaItem]) -> Vec<ElementId> {
    items.iter().map(|item| item.id().clone()).collect()
}

#[cfg(test)]
pub(crate) fn keyboard_target(
    items: &[MediaItem],
    current: Option<&ElementId>,
) -> Option<ElementId> {
    current
        .and_then(|id| items.iter().find(|item| item.id() == id))
        .or_else(|| items.first())
        .map(|item| item.id().clone())
}

#[cfg(test)]
pub(crate) fn selection_after_click(
    selected: &[ElementId],
    id: &ElementId,
    _selection_mode: bool,
    toggle_mode: bool,
) -> Vec<ElementId> {
    if toggle_mode {
        toggle(selected, id)
    } else {
        vec![id.clone()]
    }
}

#[cfg(test)]
mod tests {
    use super::super::card::{
        media_card_caption_height, media_card_height, selection_chrome_for_style,
    };
    use super::super::frame::{MediaSource, MediaState};
    use super::*;

    fn aspects(count: usize) -> Vec<f32> {
        vec![4. / 3.; count]
    }

    fn selectable_items() -> Vec<MediaItem> {
        (0..6)
            .map(|index| {
                MediaItem::new(
                    ElementId::Name(format!("item-{index}").into()),
                    format!("item-{index}.png"),
                    app::AssetType::Image,
                    MediaSource::Placeholder(MediaState::Loading),
                )
            })
            .collect()
    }

    #[test]
    fn shift_click_selects_inclusive_range_from_anchor() {
        let items = selectable_items();
        let ids = sorted_ids(&items);
        assert_eq!(
            range_selection(&items, &ids[0], &ids[2]),
            ids[0..=2].to_vec()
        );
        assert_eq!(
            range_selection(&items, &ids[2], &ids[0]),
            ids[0..=2].to_vec()
        );
        assert_eq!(
            range_selection(&items, &ids[1], &ids[1]),
            vec![ids[1].clone()]
        );
        let missing = ElementId::Name("missing".into());
        assert_eq!(
            range_selection(&items, &missing, &ids[1]),
            vec![ids[1].clone()]
        );
    }

    #[test]
    fn arrow_targets_never_wrap_rows() {
        let items = selectable_items();
        let ids = sorted_ids(&items);
        assert_eq!(arrow_target(&items, Some(&ids[2]), 3, 1), None);
        assert_eq!(arrow_target(&items, Some(&ids[3]), 3, -1), None);
        assert_eq!(arrow_target(&items, Some(&ids[1]), 3, 3), Some(4));
        assert_eq!(arrow_target(&items, None, 3, -1), Some(0));
    }

    #[test]
    fn shift_arrow_extends_range_from_anchor() {
        let items = selectable_items();
        let ids = sorted_ids(&items);
        let anchor = ids[1].clone();
        let forward = arrow_target(&items, Some(&anchor), 3, 1).unwrap();
        assert_eq!(
            range_selection(&items, &anchor, &ids[forward]),
            vec![ids[1].clone(), ids[2].clone()]
        );
        let back = arrow_target(&items, Some(&ids[2]), 3, -2).unwrap();
        assert_eq!(
            range_selection(&items, &anchor, &ids[back]),
            ids[0..=1].to_vec()
        );
    }

    #[test]
    fn justified_rows_preserve_order_and_leave_last_unstretched() {
        let rows = justify_rows(&aspects(6), 840., 12.);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].start, 0);
        assert_eq!(rows[0].end, 3);
        assert!((rows[0].height - 200.).abs() < 8.);
        assert_eq!(rows[1].start, 3);
        assert_eq!(rows[1].end, 6);
        assert_eq!(rows[1].height, 200.);
        assert!(rows[1].widths.iter().sum::<f32>() + 24. < 840.);
        let single = justify_rows(&[6.], 300., 12.);
        assert_eq!(single.len(), 1);
        assert!(single[0].height <= 200.);
        assert!(single[0].widths[0] <= 300.);
    }

    #[test]
    fn columns_follow_the_measured_container_before_the_window() {
        let window = px(1280.);
        let detail_split_body = px(620.);
        assert_eq!(container_width(px(0.), window), window);
        assert_eq!(
            container_width(detail_split_body, window),
            detail_split_body
        );
        let gap = px(16.);
        assert_eq!(
            column_count(window, Density::Comfortable, gap),
            4,
            "the whole window would fit four comfortable columns"
        );
        assert_eq!(
            column_count(
                container_width(detail_split_body, window),
                Density::Comfortable,
                gap
            ),
            2,
            "the narrowed body keeps the density minimum"
        );
    }

    #[test]
    fn card_thumbnail_requests_follow_the_rendered_card_width() {
        let size = grid_card_preview_size(px(320.), 4. / 3.);
        assert_eq!(size.width, px(320.));
        assert_eq!(size.height, px(240.));
        let fallback = grid_card_preview_size(px(0.), 0.);
        assert_eq!(fallback.width, px(1.));
        assert_eq!(fallback.height, px(100.));
    }

    #[test]
    fn column_count_tracks_density_and_width() {
        assert_eq!(column_count(px(100.), Density::Compact, px(8.)), 1);
        assert_eq!(column_count(px(140.), Density::Compact, px(8.)), 1);
        assert_eq!(column_count(px(500.), Density::Standard, px(12.)), 2);
        assert_eq!(column_count(px(900.), Density::Comfortable, px(16.)), 3);
        assert_eq!(column_count(px(0.), Density::Standard, px(12.)), 1);
        assert_eq!(column_count(px(10.), Density::Comfortable, px(16.)), 1);
    }

    #[test]
    fn grid_row_height_includes_the_caption_and_row_gap() {
        let style = theme::StyleTokens::for_style(theme::StyleTheme::Precision);
        let width = px(180.);
        let card = media_card_height(
            width,
            Density::Standard.aspect(),
            Density::Standard,
            style,
            1.,
        );
        let row = grid_row_height(width, Density::Standard, style, 1.);
        assert_eq!(row, card + Density::Standard.gap_for_style(style));
        let chrome = selection_chrome_for_style(style);
        let inset = chrome.inset();
        let stroke = chrome.stroke;
        let thumbnail =
            (width - inset - inset - stroke - stroke) * (1. / Density::Standard.aspect());
        assert!(
            card > thumbnail
                + style.space.control_gap
                + media_card_caption_height(Density::Standard, style, 1.),
            "the card reserves a row for the file name and the type and size metadata"
        );
    }

    #[test]
    fn justified_rows_reserve_the_card_caption_below_the_thumbnail() {
        let style = theme::StyleTokens::for_style(theme::StyleTheme::Precision);
        let rows = justify_rows(&aspects(3), 840., 12.);
        let heights = rows_row_heights(&rows, Density::Compact, style, 1.);
        assert_eq!(heights.len(), rows.len());
        let caption = media_card_caption_height(Density::Compact, style, 1.);
        assert!(
            heights[0] > px(rows[0].height) + caption,
            "the equal-height row includes the caption under the justified thumbnail"
        );
    }

    #[test]
    fn row_index_at_accumulates_row_heights() {
        let heights = [px(100.), px(200.), px(50.)];
        assert_eq!(row_index_at(&heights, 0.), 0);
        assert_eq!(row_index_at(&heights, 99.), 0);
        assert_eq!(row_index_at(&heights, 100.), 1);
        assert_eq!(row_index_at(&heights, 299.), 1);
        assert_eq!(row_index_at(&heights, 300.), 2);
        assert_eq!(row_index_at(&heights, 900.), 2);
        assert_eq!(row_index_at(&[], 10.), 0);
    }

    #[test]
    fn row_heights_grow_with_the_font_scale() {
        let style = theme::StyleTokens::for_style(theme::StyleTheme::Precision);
        let base = grid_row_height(px(180.), Density::Standard, style, 1.);
        let scaled = grid_row_height(px(180.), Density::Standard, style, 1.25);
        let base_caption = media_card_caption_height(Density::Standard, style, 1.);
        let scaled_caption = media_card_caption_height(Density::Standard, style, 1.25);
        let row_growth = (scaled - base).as_f32();
        let caption_growth = (scaled_caption - base_caption).as_f32();
        assert!(
            (row_growth - caption_growth).abs() < 0.01,
            "the grid row carries the full scaled caption growth"
        );
        let rows = justify_rows(&aspects(3), 840., 12.);
        let base_rows = rows_row_heights(&rows, Density::Compact, style, 1.);
        let scaled_rows = rows_row_heights(&rows, Density::Compact, style, 1.25);
        assert!(
            scaled_rows[0] > base_rows[0],
            "justified rows reserve the scaled caption height"
        );
    }

    #[test]
    fn selection_and_keyboard_targets_are_stable() {
        let ids: Vec<ElementId> = vec![
            ElementId::Name("a".into()),
            ElementId::Name("b".into()),
            ElementId::Name("c".into()),
        ];
        assert_eq!(toggle(&ids[..2], &ids[1]), vec![ids[0].clone()]);
        assert_eq!(
            selection_after_click(&ids[..1], &ids[1], false, false),
            vec![ids[1].clone()]
        );
        let items: Vec<MediaItem> = Vec::new();
        assert_eq!(keyboard_target(&items, None), None);
        assert!(sorted_ids(&items).is_empty());
    }

    #[test]
    fn justify_rows_handles_narrow_width_without_negative_height() {
        let rows = justify_rows(&[0.01, 0.01, 0.01, 0.01], 31.0, 12.0);
        assert!(!rows.is_empty());
        let covered: usize = rows.iter().map(|row| row.end - row.start).sum();
        assert_eq!(covered, 4);
        for row in &rows {
            assert!(row.height.is_finite() && row.height > 0.0);
            for &width in &row.widths {
                assert!(width.is_finite() && width > 0.0);
            }
        }
    }
}
