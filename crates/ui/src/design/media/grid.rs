extern crate gpui_kit as gpui;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::component::{Disableable as _, Sizable as _, Size, h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ListAlignment, ListState, ParentElement as _, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window,
    div, list, px, uniform_list,
};
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use super::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use super::card::{Density, MediaCard};
use super::frame::{MediaFit, MediaItem, type_label};
use super::icons::{Concept, concept};
use crate::design::{EmptyState, typography};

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
                end += 1;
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
            (available - gap * (count as f32 - 1.)) / sum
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
        if !trailing && let Some(last) = widths.last_mut() {
            let used: f32 = widths.iter().sum::<f32>() + gap * (count as f32 - 1.);
            *last += available - used;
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

pub struct MediaGridState {
    cache: gpui::Entity<ThumbnailCache>,
    focus_handles: HashMap<ElementId, FocusHandle>,
    focus: Option<ElementId>,
    grid_scroll: UniformListScrollHandle,
    rows_scroll: ListState,
    list_scroll: UniformListScrollHandle,
    visible: HashMap<ElementId, Bounds<Pixels>>,
    root_focus: FocusHandle,
    _observation: gpui::Subscription,
}

impl MediaGridState {
    pub fn new(cache: gpui::Entity<ThumbnailCache>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&cache, |_, _, cx| cx.notify());
        Self {
            cache,
            focus_handles: HashMap::new(),
            focus: None,
            grid_scroll: UniformListScrollHandle::new(),
            rows_scroll: ListState::new(0, ListAlignment::Top, px(0.)),
            list_scroll: UniformListScrollHandle::new(),
            visible: HashMap::new(),
            root_focus: cx.focus_handle(),
            _observation: observation,
        }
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

    pub fn source_focus(&self, id: &ElementId) -> Option<FocusHandle> {
        self.focus_handles.get(id).cloned()
    }

    fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }

    fn move_focus(
        &mut self,
        items: &[MediaItem],
        columns: usize,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let current = self
            .focus
            .as_ref()
            .and_then(|id| items.iter().position(|item| item.id() == id))
            .unwrap_or(0);
        let current_index = current as isize;
        let next = (current_index + delta).clamp(0, items.len() as isize - 1) as usize;
        if delta == 1 && columns > 0 && next / columns != current / columns && next < items.len()
            || delta == -1 && columns > 0 && next / columns != current / columns
        {
            return;
        }
        let id = items[next].id().clone();
        self.focus_item(&id, window, cx);
    }
}

type OpenHandler = dyn Fn(&ElementId, &mut Window, &mut App);
type ChangeHandler = dyn Fn(&Vec<ElementId>, &mut Window, &mut App);
type SortHandler = dyn Fn(&MediaSortColumn, &mut Window, &mut App);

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
            return v_flex()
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
        let viewport = window.viewport_size().width;
        let gap = density.gap(&theme);
        let columns = column_count(viewport, density, gap);
        let available = (viewport - gap * (columns.saturating_sub(1) as f32)).as_f32();
        let card_width = (available / columns as f32).max(density.minimum_width().as_f32());
        let aspects: Vec<f32> = items
            .iter()
            .map(|item| extent_aspect(item).unwrap_or(density.aspect()))
            .collect();
        let rows = justify_rows(&aspects, viewport.as_f32(), gap.as_f32());
        let root_id = ElementId::NamedChild(Arc::new(self.id.clone()), "root".into());
        let focus_handle = state.read(cx).root_focus();
        let handle_for_interest = {
            let state = state.downgrade();
            let items = items.clone();
            move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
                let Some(first) = bounds.first().copied() else {
                    return;
                };
                let viewport = window.viewport_size();
                let columns = match view {
                    MediaView::List => 1,
                    _ => column_count(viewport.width, density, gap).max(1),
                };
                let row_height = match view {
                    MediaView::List => px(LIST_ROW_HEIGHT),
                    _ => first.size.height.max(px(1.)),
                };
                let offset_y = state
                    .read_with(cx, |state, _| match view {
                        MediaView::List => state.list_scroll.0.borrow().base_handle.offset().y,
                        MediaView::Grid | MediaView::Rows => {
                            state.grid_scroll.0.borrow().base_handle.offset().y
                        }
                    })
                    .unwrap_or(px(0.));
                let start_row =
                    ((offset_y.max(px(0.)) / row_height).floor() as usize).saturating_sub(1);
                let visible_rows = (viewport.height / row_height).ceil() as usize + 3;
                let start = start_row.saturating_mul(columns);
                let end = ((start_row + visible_rows) * columns).min(items.len());
                let requests: Vec<ThumbnailRequest> = items[start.min(end)..end]
                    .iter()
                    .map(|item| {
                        ThumbnailRequest::new(
                            item.clone(),
                            gpui::Size {
                                width: px(card_width),
                                height: px(card_width / density.aspect()),
                            },
                            window.scale_factor(),
                            MediaFit::Cover,
                            DecodeTier::Thumbnail,
                        )
                    })
                    .collect();
                let visible: Vec<(ElementId, Bounds<Pixels>)> = bounds
                    .iter()
                    .enumerate()
                    .flat_map(|(row, bound)| {
                        let row = start_row + row;
                        let cell_width = bound.size.width.as_f32() / columns as f32;
                        items
                            .iter()
                            .skip(row * columns)
                            .take(columns)
                            .enumerate()
                            .map(move |(column, item)| {
                                let origin = gpui::Point {
                                    x: bound.origin.x + px(cell_width * column as f32),
                                    y: bound.origin.y,
                                };
                                (
                                    item.id().clone(),
                                    Bounds {
                                        origin,
                                        size: gpui::Size {
                                            width: px(cell_width),
                                            height: bound.size.height,
                                        },
                                    },
                                )
                            })
                    })
                    .collect();
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    let result = state.update(cx, |state, cx| {
                        state.visible = visible.iter().cloned().collect();
                        let cache = state.cache.clone();
                        if let Err(error) = cache.update(cx, |cache, cx| {
                            cache.replace_interest(requests.clone(), Vec::new(), window, cx);
                        }) {
                            logging::debug!(reason = %error, "thumbnail cache update dropped");
                        }
                    });
                    if let Err(error) = result {
                        logging::debug!(reason = %error, "grid interest update dropped");
                    }
                });
            }
        };
        let root = div()
            .id(root_id)
            .relative()
            .size_full()
            .track_focus(&focus_handle)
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
                let open = self.on_open.clone();
                let change = self.on_change.clone();
                move |event: &KeyDownEvent, window, cx| {
                    if disabled {
                        return;
                    }
                    let key = event.keystroke.key.as_str();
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
                                    handler(&vec![id.clone()], window, cx);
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
                        "up" => Some(-(columns as isize)),
                        "down" => Some(columns as isize),
                        _ => None,
                    } {
                        if let Err(error) = state.update(cx, |state, cx| {
                            state.move_focus(&items, columns, delta, window, cx);
                        }) {
                            logging::debug!(reason = %error, "grid keyboard move dropped");
                        }
                    }
                }
            })
            .on_children_prepainted(handle_for_interest);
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
                                let row_element = h_flex().w_full().gap(gap).children(
                                    items_for_render[start..end].iter().map(|item| {
                                        grid_card(
                                            item,
                                            density,
                                            selection_mode,
                                            disabled,
                                            selected_for_render.contains(item.id()),
                                            &selected_for_render,
                                            &state_for_render,
                                            &open,
                                            &change,
                                            window,
                                            cx,
                                        )
                                    }),
                                );
                                rendered.push(row_element.into_any_element());
                            }
                            rendered
                        },
                    )
                    .track_scroll(&scroll),
                )
                .into_any_element()
            }
            MediaView::Rows => {
                let row_state = state.read(cx).rows_scroll.clone();
                let known_rows = row_state.item_count();
                if known_rows != rows.len() {
                    row_state.splice(0..known_rows, rows.len());
                }
                let items_for_render = items.clone();
                let row_descriptors = rows.clone();
                let state_for_render = state.clone();
                let selected_for_render = selected.clone();
                let open = open.clone();
                let change = change.clone();
                root.child(list(row_state, move |index, window, cx| {
                    let Some(row) = row_descriptors.get(index) else {
                        return gpui::div().into_any_element();
                    };
                    h_flex()
                        .w_full()
                        .gap(gap)
                        .h(px(row.height))
                        .items_start()
                        .children(row.widths.iter().enumerate().filter_map(|(offset, width)| {
                            items_for_render.get(row.start + offset).map(|item| {
                                let card = grid_card(
                                    item,
                                    density,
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
                                    .child(card)
                                    .into_any_element()
                            })
                        }))
                        .into_any_element()
                }))
                .into_any_element()
            }
            MediaView::List => {
                let state_for_render = state.clone();
                let items_for_render = items.clone();
                let selected_for_render = selected.clone();
                let open = open.clone();
                let change = change.clone();
                let sort_column = self.sort.map(|(column, _)| column);
                let list_id = ElementId::NamedChild(Arc::new(self.id.clone()), "list".into());
                let scroll = state.read(cx).list_scroll.clone();
                root.child(
                    v_flex()
                        .size_full()
                        .child(list_header(&theme, sort_column, sort_changes, cx))
                        .child(
                            uniform_list(
                                list_id,
                                items_for_render.len(),
                                move |range: Range<usize>, window, cx| {
                                    range
                                        .filter_map(|index| {
                                            items_for_render.get(index).map(|item| {
                                                list_row(
                                                    item,
                                                    density,
                                                    size,
                                                    disabled,
                                                    selected_for_render.contains(item.id()),
                                                    &selected_for_render,
                                                    &state_for_render,
                                                    &open,
                                                    &change,
                                                    window,
                                                    cx,
                                                )
                                            })
                                        })
                                        .collect()
                                },
                            )
                            .track_scroll(&scroll),
                        ),
                )
                .into_any_element()
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card construction threads the grid's handlers and layout state through one call."
)]
fn grid_card(
    item: &MediaItem,
    density: Density,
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
            width: px(180.),
            height: px(180. / density.aspect()),
        },
        window.scale_factor(),
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    );
    let presentation = state.read(cx).cache.read(cx).presentation(&request);
    let focus = state.read(cx).source_focus(item.id());
    let mut card = MediaCard::new(item.id().clone(), item.clone())
        .density(density)
        .selection_mode(selection_mode)
        .selected(selected)
        .disabled(disabled)
        .presentation(presentation)
        .on_open({
            let id = item.id().clone();
            let open = open.clone();
            let change = change.clone();
            let selected_ids = selected_ids.clone();
            move |event, window, cx| {
                let modifiers = event.modifiers();
                if matches!(event, ClickEvent::Keyboard(_)) {
                    if let Some(handler) = &open {
                        handler(&id, window, cx);
                    }
                } else if selection_mode || modifiers.shift || modifiers.secondary(cx) {
                    if let Some(handler) = &change {
                        handler(&toggle(&selected_ids, &id), window, cx);
                    }
                } else if let Some(handler) = &open {
                    handler(&id, window, cx);
                }
            }
        })
        .on_change({
            let id = item.id().clone();
            let change = change.clone();
            let selected_ids = selected_ids.clone();
            move |next, window, cx| {
                if let Some(handler) = &change {
                    if selection_mode {
                        if *next {
                            handler(&toggle(&selected_ids, &id), window, cx);
                        } else {
                            handler(&remove(&selected_ids, &id), window, cx);
                        }
                    } else if *next {
                        handler(&vec![id.clone()], window, cx);
                    } else {
                        handler(&Vec::new(), window, cx);
                    }
                }
            }
        });
    if let Some(focus) = focus {
        card = card.focus(focus);
    }
    card.into_any_element()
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

fn list_header(
    theme: &AppTheme,
    _sort: Option<MediaSortColumn>,
    on_sort: Option<Rc<SortHandler>>,
    cx: &App,
) -> AnyElement {
    use MediaSortColumn as Column;
    h_flex()
        .w_full()
        .h(px(32.))
        .px(px(8.))
        .border_b(theme.style.border.divider_width)
        .border_color(theme.colors.border.subtle)
        .children(
            [
                Column::Name,
                Column::Type,
                Column::Extent,
                Column::Size,
                Column::Modified,
            ]
            .into_iter()
            .map(|column| {
                let handler = on_sort.clone();
                let text = typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(column.label());
                div()
                    .flex_1()
                    .min_w_0()
                    .on_click(move |_, window, cx| {
                        if let Some(handler) = &handler {
                            handler(&column, window, cx);
                        }
                    })
                    .child(text)
            }),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "List row construction threads the grid's handlers and layout state through one call."
)]
fn list_row(
    item: &MediaItem,
    density: Density,
    size: Size,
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
    .presentation(presentation)
    .paint_size(Some(gpui::Size {
        width: px(LIST_THUMBNAIL),
        height: px(LIST_THUMBNAIL),
    }));
    thumbnail = thumbnail.filmstrip(true);
    let id = item.id().clone();
    let open = open.clone();
    let change = change.clone();
    let selected_ids = selected_ids.clone();
    let base_color = if selected {
        theme.state_layer(theme.colors.surface.raised, theme::Interaction::Selected)
    } else {
        theme.colors.surface.raised
    };
    let hover_color = theme.state_layer(theme.colors.surface.raised, theme::Interaction::Hover);
    h_flex()
        .id(ElementId::NamedChild(
            Arc::new(item.id().clone()),
            "row".into(),
        ))
        .w_full()
        .h(px(LIST_ROW_HEIGHT))
        .px(px(8.))
        .gap(theme.style.space.control_gap)
        .items_center()
        .bg(base_color)
        .when(!disabled, move |row| {
            row.hover(move |style| style.bg(hover_color))
        })
        .when(disabled, |row| row.opacity(theme.style.disabled_opacity()))
        .on_click({
            let id = id.clone();
            move |event, window, cx| {
                if disabled {
                    return;
                }
                cx.stop_propagation();
                if event.modifiers().secondary(cx) || event.modifiers().shift {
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
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(extent_label(item)),
        )
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(size_label(item)),
        )
        .when(density == Density::Comfortable, |row| {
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
    use super::*;

    fn aspects(count: usize) -> Vec<f32> {
        vec![4. / 3.; count]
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
    fn column_count_tracks_density_and_width() {
        assert_eq!(column_count(px(100.), Density::Compact, px(8.)), 1);
        assert_eq!(column_count(px(140.), Density::Compact, px(8.)), 1);
        assert_eq!(column_count(px(500.), Density::Standard, px(12.)), 2);
        assert_eq!(column_count(px(900.), Density::Comfortable, px(16.)), 3);
        assert_eq!(column_count(px(0.), Density::Standard, px(12.)), 1);
        assert_eq!(column_count(px(10.), Density::Comfortable, px(16.)), 1);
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
}
