use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use gpui_kit::base::text::editor_host::{BlockNode, FlowPosition, RenderContext};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use theme::AppTheme;

use crate::document::{Align, BlockId, TableGrid, TableRow, leaf_key};
use crate::table::TableMap;

const CELL_PADDING_X: Pixels = px(12.);
const CELL_PADDING_Y: Pixels = px(7.);
const COMPACT_COLUMN_MIN: Pixels = px(64.);
const COMPACT_COLUMN_MAX: Pixels = px(84.);
const READABLE_COLUMN_MIN: Pixels = px(120.);
const COLUMN_MIN_WIDTH_MAX: Pixels = px(260.);
const COMPACT_COLUMN_UNITS: f32 = 6.0;
const TEXT_UNIT_WIDTH: f32 = 7.0;
const CELL_WIDTH_OVERHEAD: f32 = 28.0;
const COLUMN_WEIGHT_MIN: f32 = 2.0;
const COLUMN_WEIGHT_MAX: f32 = 24.0;
const TABLE_GRID_UNIT: f32 = 8.0;
const TABLE_GRID_MAX_COLUMNS: usize = 9_999;

#[derive(Clone, Default)]
pub(crate) struct ReferenceChipWidths {
    state: Arc<Mutex<ReferenceChipWidthsState>>,
}

#[derive(Default)]
struct ReferenceChipWidthsState {
    default_max_width: Option<Pixels>,
    cell_max_widths: HashMap<u64, Pixels>,
}

impl ReferenceChipWidths {
    pub(crate) fn set_default(&self, width: Option<Pixels>) {
        if let Ok(mut state) = self.state.lock() {
            state.default_max_width = width;
        }
    }

    pub(crate) fn set_cell_range(&self, block: BlockId, leaves: Range<u32>, width: Pixels) {
        if let Ok(mut state) = self.state.lock() {
            for leaf in leaves {
                state.cell_max_widths.insert(leaf_key(block, leaf), width);
            }
        }
    }

    pub(crate) fn width_for(&self, key: u64) -> Option<Pixels> {
        self.state.lock().ok().and_then(|state| {
            state
                .cell_max_widths
                .get(&key)
                .copied()
                .or(state.default_max_width)
        })
    }

    pub(crate) fn clear_cells(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.cell_max_widths.clear();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableColumnLayout {
    weights: Vec<f32>,
    min_widths: Vec<Pixels>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResolvedTableColumns {
    pub(crate) widths: Vec<Pixels>,
    pub(crate) total_width: Pixels,
}

#[derive(Clone, Debug)]
pub(crate) struct TableColumnMetrics {
    column_units: Vec<f32>,
    row_units: Vec<Vec<f32>>,
    layout: Arc<TableColumnLayout>,
}

impl TableColumnMetrics {
    pub(crate) fn from_grid_projected(
        grid: &TableGrid,
        projected: impl Fn(usize, usize, usize, &str) -> String,
    ) -> Self {
        crate::contracts::record_full_table_projection();
        let columns = grid
            .rows
            .iter()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(0)
            .max(grid.column_aligns.len());
        let mut column_units = vec![0.0_f32; columns];
        let mut row_units = Vec::with_capacity(grid.rows.len());
        for (row_index, row) in grid.rows.iter().enumerate() {
            let mut current_row_units = vec![0.0_f32; columns];
            for (cell_index, cell) in row.cells.iter().enumerate() {
                let cell_units = cell_line_units(cell, |paragraph_index, leaf| {
                    projected(row_index, cell_index, paragraph_index, &leaf.text)
                });
                contribute_column_units(
                    &mut current_row_units,
                    cell_index,
                    cell.col_span.max(1) as usize,
                    cell_units,
                );
            }
            for (column, value) in current_row_units.iter().enumerate() {
                if let Some(target) = column_units.get_mut(column) {
                    *target = target.max(*value);
                }
            }
            row_units.push(current_row_units);
        }
        let layout = Arc::new(TableColumnLayout::from_units(column_units.clone()));
        Self {
            column_units,
            row_units,
            layout,
        }
    }

    pub(crate) fn from_grid_mapped(
        grid: &TableGrid,
        column_count: usize,
        cell_columns: &[Vec<usize>],
        projected: impl Fn(usize, usize, usize, &str) -> String,
    ) -> Self {
        crate::contracts::record_full_table_projection();
        let mut column_units = vec![0.0_f32; column_count];
        let mut row_units = Vec::with_capacity(grid.rows.len());
        for (row_index, row) in grid.rows.iter().enumerate() {
            let mut current_row_units = vec![0.0_f32; column_count];
            for (cell_index, cell) in row.cells.iter().enumerate() {
                let column = cell_columns
                    .get(row_index)
                    .and_then(|row| row.get(cell_index))
                    .copied()
                    .unwrap_or(cell_index);
                let cell_units = cell_line_units(cell, |paragraph_index, leaf| {
                    projected(row_index, cell_index, paragraph_index, &leaf.text)
                });
                contribute_column_units(
                    &mut current_row_units,
                    column,
                    cell.col_span.max(1) as usize,
                    cell_units,
                );
            }
            for (column, value) in current_row_units.iter().enumerate() {
                if let Some(target) = column_units.get_mut(column) {
                    *target = target.max(*value);
                }
            }
            row_units.push(current_row_units);
        }
        let layout = Arc::new(TableColumnLayout::from_units(column_units.clone()));
        Self {
            column_units,
            row_units,
            layout,
        }
    }

    pub(crate) fn update_row(
        &mut self,
        row_index: usize,
        row: &TableRow,
        cell_columns: Option<&[usize]>,
        projected: impl Fn(usize, usize, &str) -> String,
    ) -> bool {
        let columns = self.column_units.len();
        let mut next_row_units = vec![0.0_f32; columns];
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let column = cell_columns
                .and_then(|row_cols| row_cols.get(cell_index).copied())
                .unwrap_or(cell_index);
            let cell_units = cell_line_units(cell, |paragraph_index, leaf| {
                projected(cell_index, paragraph_index, &leaf.text)
            });
            contribute_column_units(
                &mut next_row_units,
                column,
                cell.col_span.max(1) as usize,
                cell_units,
            );
        }
        let Some(existing_row) = self.row_units.get_mut(row_index) else {
            return true;
        };
        let previous_row_units = std::mem::replace(existing_row, next_row_units);
        let mut column_units_changed = false;
        for column in 0..columns {
            let old_value = previous_row_units.get(column).copied().unwrap_or(0.0);
            let new_value = self
                .row_units
                .get(row_index)
                .and_then(|units| units.get(column).copied())
                .unwrap_or(0.0);
            let current_max = self.column_units.get(column).copied().unwrap_or(0.0);
            if new_value > current_max {
                if let Some(slot) = self.column_units.get_mut(column) {
                    *slot = new_value;
                }
                column_units_changed = true;
            } else if old_value >= current_max && new_value < old_value {
                let recomputed = self
                    .row_units
                    .iter()
                    .map(|units| units.get(column).copied().unwrap_or(0.0))
                    .fold(0.0_f32, f32::max);
                if (recomputed - current_max).abs() > f32::EPSILON {
                    if let Some(slot) = self.column_units.get_mut(column) {
                        *slot = recomputed;
                    }
                    column_units_changed = true;
                }
            }
        }
        if !column_units_changed {
            return false;
        }
        let next_layout = TableColumnLayout::from_units(self.column_units.clone());
        if next_layout == *self.layout {
            return false;
        }
        self.layout = Arc::new(next_layout);
        true
    }

    pub(crate) fn layout(&self) -> Arc<TableColumnLayout> {
        self.layout.clone()
    }

    pub(crate) fn row_count(&self) -> usize {
        self.row_units.len()
    }

    pub(crate) fn columns(&self) -> usize {
        self.column_units.len()
    }
}

impl TableColumnLayout {
    #[cfg(test)]
    pub(crate) fn from_grid_projected(
        grid: &TableGrid,
        projected: impl Fn(usize, usize, usize, &str) -> String,
    ) -> Self {
        TableColumnMetrics::from_grid_projected(grid, projected)
            .layout
            .as_ref()
            .clone()
    }

    fn from_units(units: Vec<f32>) -> Self {
        let weights = units
            .iter()
            .map(|units| units.clamp(COLUMN_WEIGHT_MIN, COLUMN_WEIGHT_MAX))
            .collect();
        let min_widths = units
            .iter()
            .map(|units| readable_column_min_width(*units))
            .collect();
        Self {
            weights,
            min_widths,
        }
    }

    pub(crate) fn weight(&self, column: usize) -> f32 {
        self.weights.get(column).copied().unwrap_or(COLUMN_WEIGHT_MIN)
    }

    pub(crate) fn min_width(&self, column: usize) -> Pixels {
        self.min_widths
            .get(column)
            .copied()
            .unwrap_or(COMPACT_COLUMN_MIN)
    }

    pub(crate) fn min_total_width(&self) -> Pixels {
        self.min_widths.iter().copied().fold(Pixels::ZERO, |sum, width| sum + width)
    }

    #[cfg(test)]
    pub(crate) fn columns(&self) -> usize {
        self.min_widths.len()
    }

    pub(crate) fn resolve(&self, viewport_width: Pixels) -> ResolvedTableColumns {
        let min_total = self.min_total_width();
        if self.min_widths.is_empty() {
            return ResolvedTableColumns {
                widths: Vec::new(),
                total_width: Pixels::ZERO,
            };
        }
        if viewport_width <= min_total {
            return ResolvedTableColumns {
                widths: self.min_widths.clone(),
                total_width: min_total,
            };
        }
        let extra = viewport_width - min_total;
        let total_weight: f32 = self
            .weights
            .iter()
            .copied()
            .filter(|weight| weight.is_finite() && *weight > 0.)
            .sum();
        let mut widths = Vec::with_capacity(self.min_widths.len());
        let mut assigned = Pixels::ZERO;
        let last_index = self.min_widths.len().saturating_sub(1);
        for index in 0..self.min_widths.len() {
            let min_width = self.min_width(index);
            let width = if index == last_index {
                (viewport_width - assigned).max(min_width)
            } else if total_weight > 0. {
                let weight = self.weight(index).max(0.);
                min_width + extra * (weight / total_weight)
            } else {
                min_width + extra * (1.0 / self.min_widths.len() as f32)
            };
            assigned += width;
            widths.push(width);
        }
        ResolvedTableColumns {
            widths,
            total_width: viewport_width,
        }
    }
}

fn cell_line_units(
    cell: &crate::document::TableCell,
    mut project: impl FnMut(usize, &crate::document::Leaf) -> String,
) -> f32 {
    cell.paragraphs
        .iter()
        .enumerate()
        .map(|(index, paragraph)| line_units(&project(index, paragraph)))
        .fold(0.0_f32, f32::max)
}

fn contribute_column_units(units: &mut [f32], column: usize, span: usize, cell_units: f32) {
    let span = span.max(1);
    let contribution = cell_units / span as f32;
    let end = column.saturating_add(span).min(units.len());
    for unit in units.iter_mut().take(end).skip(column) {
        *unit = unit.max(contribution);
    }
}

fn line_units(text: &str) -> f32 {
    text.split('\n')
        .map(|line| {
            line.chars()
                .map(|character| if character.is_ascii() { 1.0 } else { 2.0 })
                .sum::<f32>()
        })
        .fold(0.0_f32, f32::max)
}

fn readable_column_min_width(units: f32) -> Pixels {
    let content_width = units * TEXT_UNIT_WIDTH + CELL_WIDTH_OVERHEAD;
    if units <= COMPACT_COLUMN_UNITS {
        px(content_width.clamp(COMPACT_COLUMN_MIN.as_f32(), COMPACT_COLUMN_MAX.as_f32()))
    } else {
        px(content_width.clamp(
            READABLE_COLUMN_MIN.as_f32(),
            COLUMN_MIN_WIDTH_MAX.as_f32(),
        ))
    }
}

fn spanned_column_width(widths: &[Pixels], column: usize, span: usize) -> Pixels {
    let end = column.saturating_add(span.max(1)).min(widths.len());
    widths
        .iter()
        .take(end)
        .skip(column)
        .copied()
        .fold(Pixels::ZERO, |sum, width| sum + width)
}

fn table_grid_columns(widths: &[Pixels]) -> (u16, Vec<(i16, i16)>) {
    if widths.is_empty() {
        return (1, Vec::new());
    }
    if widths.len() > TABLE_GRID_MAX_COLUMNS {
        let ranges = (0..widths.len())
            .map(|index| {
                let slot = index.min(TABLE_GRID_MAX_COLUMNS - 1);
                let start = i16::try_from(slot + 1).unwrap_or(i16::MAX);
                let end = i16::try_from(slot + 2).unwrap_or(i16::MAX);
                (start, end)
            })
            .collect();
        let columns = u16::try_from(TABLE_GRID_MAX_COLUMNS).unwrap_or(u16::MAX);
        return (columns, ranges);
    }
    let mut units: Vec<usize> = widths
        .iter()
        .map(|width| ((width.as_f32() / TABLE_GRID_UNIT).round() as usize).max(1))
        .collect();
    let desired_columns = units
        .iter()
        .copied()
        .fold(0_usize, usize::saturating_add);
    if desired_columns > TABLE_GRID_MAX_COLUMNS {
        let extra_budget = TABLE_GRID_MAX_COLUMNS - widths.len();
        let total_width: f32 = widths.iter().map(|width| width.as_f32().max(1.)).sum();
        if total_width > 0. {
            let mut accumulated = 0.0_f32;
            let mut previous_extra = 0_usize;
            for (unit, width) in units.iter_mut().zip(widths) {
                accumulated += width.as_f32().max(1.);
                let target_extra =
                    (((accumulated / total_width) * extra_budget as f32).floor() as usize)
                        .min(extra_budget);
                let extra = target_extra.saturating_sub(previous_extra);
                previous_extra += extra;
                *unit = 1 + extra;
            }
        }
    }
    let mut cursor = 0_usize;
    let mut ranges = Vec::with_capacity(widths.len());
    for unit in units {
        let start = cursor + 1;
        cursor += unit;
        let end = cursor + 1;
        ranges.push((
            i16::try_from(start).unwrap_or(i16::MAX),
            i16::try_from(end).unwrap_or(i16::MAX),
        ));
    }
    let columns = u16::try_from(cursor.max(1)).unwrap_or(u16::MAX);
    (columns, ranges)
}

fn grid_column_span(ranges: &[(i16, i16)], column: usize, span: usize) -> (i16, i16) {
    let start = ranges
        .get(column)
        .map(|range| range.0)
        .unwrap_or(1);
    let end = column
        .saturating_add(span.max(1))
        .checked_sub(1)
        .and_then(|last| ranges.get(last))
        .map(|range| range.1)
        .unwrap_or(start.saturating_add(1));
    (start, end.max(start.saturating_add(1)))
}

#[derive(Clone)]
pub(crate) struct TableRowRender {
    pub(crate) block: BlockId,
    pub(crate) row_index: usize,
    pub(crate) row_count: usize,
    pub(crate) bottom_gap: bool,
    pub(crate) row_revision: u64,
    pub(crate) has_composition: bool,
    pub(crate) layout: Arc<TableColumnLayout>,
    pub(crate) cells: Vec<TableRowCell>,
}

#[derive(Clone)]
pub(crate) struct TableRowCell {
    pub(crate) header: bool,
    pub(crate) align: Option<Align>,
    pub(crate) leaf_range: Range<u32>,
    pub(crate) paragraphs: Vec<BlockNode>,
}

#[derive(Clone)]
pub(crate) struct TableBandRender {
    pub(crate) block: BlockId,
    pub(crate) width: usize,
    pub(crate) row_count: usize,
    pub(crate) start_row: usize,
    pub(crate) end_row: usize,
    pub(crate) row_revisions: Vec<u64>,
    pub(crate) has_composition: bool,
    pub(crate) layout: Arc<TableColumnLayout>,
    pub(crate) cells: Vec<TableBandCell>,
}

impl TableBandRender {
    pub(crate) fn leaf_range_len(&self) -> usize {
        self.cells.iter().map(|cell| cell.leaf_range.len()).sum()
    }
}

#[derive(Clone)]
pub(crate) struct TableBandCell {
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) col_span: u16,
    pub(crate) row_span: u16,
    pub(crate) header: bool,
    pub(crate) role: gpui_kit::Role,
    pub(crate) paragraphs: Vec<BlockNode>,
    pub(crate) leaf_range: Range<u32>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_table_row(
    row: &TableRowRender,
    selected_leaves: &[u32],
    render_context: &RenderContext,
    theme: &AppTheme,
    viewport_width: Pixels,
    scroll_x: Pixels,
    chip_widths: &ReferenceChipWidths,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = &theme.colors;
    let resolved = row.layout.resolve(viewport_width);
    let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
    let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
    let last = row.cells.len().saturating_sub(1);
    let mut cells = Vec::with_capacity(row.cells.len());
    for (column, cell) in row.cells.iter().enumerate() {
        let column_width = resolved
            .widths
            .get(column)
            .copied()
            .unwrap_or(COMPACT_COLUMN_MIN);
        let chip_max_width = (column_width - CELL_PADDING_X * 2. - px(4.)).max(px(1.));
        chip_widths.set_cell_range(row.block, cell.leaf_range.clone(), chip_max_width);
        let selected = selected_leaves
            .iter()
            .any(|leaf| cell.leaf_range.contains(leaf));
        let container = div()
            .id(ElementId::NamedInteger(
                "rich-text-table-cell".into(),
                paragraph_key(row.block, row.row_index, column, 0),
            ))
            .w(column_width)
            .flex_shrink_0()
            .role(match (cell.header, row.row_index) {
                (true, 0) => gpui_kit::Role::ColumnHeader,
                (true, _) => gpui_kit::Role::RowHeader,
                (false, _) => gpui_kit::Role::Cell,
            })
            .aria_row_index(row.row_index)
            .aria_column_index(column)
            .flex()
            .flex_col()
            .justify_center()
            .overflow_hidden()
            .px(CELL_PADDING_X)
            .py(CELL_PADDING_Y)
            .border_color(colors.border.default)
            .border_b_1()
            .when(column == 0, |this| this.border_l_1())
            .when(column == last, |this| this.border_r_1())
            .when(row.row_index == 0, |this| this.border_t_1())
            .when(cell.header, |this| this.bg(colors.surface.sunken))
            .when(cell.align == Some(Align::Center), |this| {
                this.items_center()
            })
            .when(cell.align == Some(Align::Right), |this| this.items_end())
            .relative()
            .when(selected, |this| {
                this.child(div().absolute().inset_0().bg(colors.state.selected))
            })
            .children(render_paragraphs(
                &cell.paragraphs,
                row.block,
                row.row_index,
                column,
                render_context,
                window,
                cx,
            ));
        cells.push(container.into_any_element());
    }
    div()
        .id((
            "rich-text-table-row",
            (row.block.0 << 32) | row.row_index as u64,
        ))
        .flex()
        .flex_row()
        .w(resolved.total_width)
        .flex_shrink_0()
        .ml(px(-scroll_x.as_f32()))
        .role(gpui_kit::Role::Row)
        .aria_row_index(row.row_index)
        .aria_row_count(row.row_count)
        .when(row.bottom_gap, |this| {
            this.pb(render_context.style().paragraph_gap())
        })
        .children(cells)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_table_band(
    band: &TableBandRender,
    selected_leaves: &[u32],
    render_context: &RenderContext,
    theme: &AppTheme,
    viewport_width: Pixels,
    scroll_x: Pixels,
    chip_widths: &ReferenceChipWidths,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = &theme.colors;
    let resolved = band.layout.resolve(viewport_width);
    let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
    let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
    let (grid_columns, column_ranges) = table_grid_columns(&resolved.widths);
    let first_row = band.cells.first().map(|cell| cell.row).unwrap_or(0);
    let mut grid = div()
        .id((
            "rich-text-table-band",
            (band.block.0 << 32) | first_row as u64,
        ))
        .role(if band.start_row == 0 {
            gpui_kit::Role::Table
        } else {
            gpui_kit::Role::RowGroup
        })
        .aria_row_count(band.row_count)
        .aria_column_count(band.width)
        .grid()
        .grid_cols(grid_columns)
        .w(resolved.total_width)
        .flex_shrink_0()
        .ml(px(-scroll_x.as_f32()));
    for cell in &band.cells {
        let column_width =
            spanned_column_width(&resolved.widths, cell.column, cell.col_span as usize);
        let chip_max_width = (column_width - CELL_PADDING_X * 2. - px(4.)).max(px(1.));
        chip_widths.set_cell_range(band.block, cell.leaf_range.clone(), chip_max_width);
        let (column_start, column_end) =
            grid_column_span(&column_ranges, cell.column, cell.col_span as usize);
        let selected = selected_leaves
            .iter()
            .any(|leaf| cell.leaf_range.contains(leaf));
        let container = div()
            .id(ElementId::NamedInteger(
                "rich-text-table-cell".into(),
                paragraph_key(band.block, cell.row, cell.column, 0),
            ))
            .relative()
            .role(cell.role)
            .aria_row_index(cell.row)
            .aria_column_index(cell.column)
            .col_start(column_start)
            .col_end(column_end)
            .row_span(cell.row_span)
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(colors.border.default)
            .px(CELL_PADDING_X)
            .py(CELL_PADDING_Y)
            .when(cell.header, |this| this.bg(colors.surface.sunken))
            .when(selected, |this| {
                this.child(div().absolute().inset_0().bg(colors.state.selected))
            })
            .children(render_paragraphs(
                &cell.paragraphs,
                band.block,
                cell.row,
                cell.column,
                render_context,
                window,
                cx,
            ));
        grid = grid.child(container);
    }
    grid.into_any_element()
}

pub(crate) fn render_table_scroll_indicator(
    viewport_width: Pixels,
    total_width: Pixels,
    scroll_x: Pixels,
    theme: &AppTheme,
) -> Option<AnyElement> {
    if viewport_width <= Pixels::ZERO || total_width <= viewport_width + px(0.5) {
        return None;
    }
    let max_scroll = total_width - viewport_width;
    let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
    let ratio = (viewport_width / total_width).clamp(0., 1.);
    let thumb_width = (viewport_width * ratio).max(px(24.)).min(viewport_width);
    let progress = scroll_x / max_scroll;
    let thumb_left = (viewport_width - thumb_width) * progress;
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(6.))
            .bg(theme.colors.border.subtle)
            .rounded(px(3.))
            .child(
                div()
                    .absolute()
                    .left(thumb_left)
                    .top(px(1.))
                    .h(px(4.))
                    .w(thumb_width)
                    .rounded(px(2.))
                    .bg(theme.colors.text.muted),
            )
            .into_any_element(),
    )
}

fn render_paragraphs(
    paragraphs: &[BlockNode],
    block: BlockId,
    row: usize,
    column: usize,
    render_context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let nodes: Vec<&BlockNode> = paragraphs.iter().collect();
    paragraphs
        .iter()
        .enumerate()
        .map(|(index, node)| {
            node.render_with_id(
                ElementId::NamedInteger(
                    "rich-text-table-paragraph".into(),
                    paragraph_key(block, row, column, index),
                ),
                FlowPosition::at(&nodes, index, index + 1 == nodes.len()),
                render_context,
                window,
                cx,
            )
        })
        .collect()
}

fn paragraph_key(block: BlockId, row: usize, column: usize, paragraph: usize) -> u64 {
    block.0.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ ((row as u64) << 42)
        ^ ((column as u64) << 21)
        ^ paragraph as u64
}

pub(crate) fn table_bands(grid: &TableGrid) -> Vec<(usize, usize)> {
    let mut bands = Vec::new();
    let mut start = 0;
    while start < grid.rows.len() {
        let mut end = start + 1;
        while end < grid.rows.len() {
            let mut required = end;
            for (row_index, row) in grid.rows.iter().enumerate().take(end).skip(start) {
                for cell in &row.cells {
                    required = required.max(row_index + cell.row_span as usize);
                }
            }
            if required <= end {
                break;
            }
            end = required.min(grid.rows.len());
        }
        bands.push((start, end));
        start = end;
    }
    bands
}

pub(crate) fn table_cell_columns(grid: &TableGrid, map: &TableMap) -> Vec<Vec<usize>> {
    let mut columns: Vec<Vec<Option<usize>>> = grid
        .rows
        .iter()
        .map(|row| vec![None; row.cells.len()])
        .collect();
    if map.width > 0 {
        for (slot, &(row, cell)) in map.slots.iter().enumerate() {
            if let Some(column @ None) = columns.get_mut(row).and_then(|row| row.get_mut(cell)) {
                *column = Some(slot % map.width);
            }
        }
    }
    columns
        .into_iter()
        .map(|row| row.into_iter().map(|col| col.unwrap_or(0)).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Leaf, TableCell, TableRow};

    fn cell(paragraphs: &[&str]) -> TableCell {
        TableCell {
            header: false,
            row_span: 1,
            col_span: 1,
            col_widths: None,
            align: None,
            paragraphs: paragraphs
                .iter()
                .map(|text| Leaf {
                    text: (*text).to_string(),
                    ..Leaf::default()
                })
                .collect(),
        }
    }

    fn grid(rows: Vec<Vec<TableCell>>) -> TableGrid {
        TableGrid::from_rows(
            rows.into_iter().map(TableRow::new).collect(),
            Vec::new(),
        )
    }

    #[test]
    fn compact_columns_stay_narrow_and_prose_is_capped() {
        let layout = TableColumnLayout::from_grid_projected(
            &grid(vec![vec![
                cell(&["1"]),
                cell(&["固定"]),
                cell(&[
                    "这是一段很长的叙述性文字，用来验证多段落的单元格不会把列权重叠加到失控。",
                    "第二段同样很长，但是列宽应该按段落最大行宽计算，而不是把所有段落累加起来。",
                ]),
            ]]),
            |_, _, _, text| text.to_string(),
        );
        assert_eq!(layout.columns(), 3);
        assert!(layout.min_width(0) >= px(64.) && layout.min_width(0) <= px(84.));
        assert!(layout.min_width(1) >= px(64.) && layout.min_width(1) <= px(84.));
        assert!(layout.min_width(2) >= px(120.) && layout.min_width(2) <= px(260.));
        assert!(layout.min_width(2) > layout.min_width(0) * 2.);
        assert!(layout.weight(2) <= 24.);
    }

    #[test]
    fn reference_column_uses_projected_display_label() {
        let layout = TableColumnLayout::from_grid_projected(
            &grid(vec![vec![
                cell(&["镜号"]),
                cell(&["@{entity/su-bai-closeup}"]),
                cell(&["长叙述"]),
            ]]),
            |_, cell_index, _, _| match cell_index {
                1 => "苏白 · 阳墓村白衣特写".to_string(),
                _ => "固定".to_string(),
            },
        );
        assert!(layout.min_width(1) >= px(120.));
        assert!(layout.min_width(1) <= px(260.));
        assert!(layout.min_width(1) > layout.min_width(0));
        assert!(layout.weight(1) > layout.weight(0));
    }

    #[test]
    fn narrow_viewport_keeps_readable_columns_and_overflows_horizontally() {
        let layout = TableColumnLayout::from_grid_projected(
            &grid(vec![vec![
                cell(&["1"]),
                cell(&["苏白 · 阳墓村白衣特写与随身器物清单"]),
                cell(&["wang-xiulan/base/media-name"]),
            ]]),
            |_, _, _, text| text.to_string(),
        );
        let narrow = layout.resolve(px(280.));
        assert!(narrow.total_width > px(280.));
        assert_eq!(narrow.total_width, layout.min_total_width());
        assert_eq!(narrow.widths, layout.min_widths);
        assert!(narrow.widths[1] >= px(120.));
        assert!(narrow.widths[1] <= px(260.));
    }

    #[test]
    fn wide_tables_stay_within_grid_track_limit() {
        let widths = vec![px(260.); 700];
        let (columns, ranges) = table_grid_columns(&widths);
        assert_eq!(ranges.len(), widths.len());
        assert!(usize::from(columns) <= TABLE_GRID_MAX_COLUMNS);
        let mut previous_end = 1;
        for (start, end) in ranges {
            assert_eq!(start, previous_end);
            assert!(end > start);
            previous_end = end;
        }
        assert_eq!(
            previous_end,
            i16::try_from(usize::from(columns) + 1).expect("grid line fits")
        );
        assert!(previous_end <= 10_000);
    }

    #[test]
    fn wide_viewport_distributes_remaining_space_by_weight() {
        let layout = TableColumnLayout::from_grid_projected(
            &grid(vec![vec![cell(&["1"]), cell(&["苏白 · 阳墓村白衣特写"])]]),
            |_, _, _, text| text.to_string(),
        );
        let resolved = layout.resolve(px(1200.));
        assert_eq!(resolved.total_width, px(1200.));
        assert!(resolved.widths[0] >= layout.min_width(0));
        assert!(resolved.widths[1] >= layout.min_width(1));
        assert!(resolved.widths[1] > resolved.widths[0]);
        let total: Pixels = resolved.widths.iter().copied().sum();
        assert!((total - px(1200.)).abs() <= px(1.));
    }
}
