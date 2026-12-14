use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::text::editor_host::{BlockNode, FlowPosition, RenderContext};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use theme::AppTheme;

use crate::document::{Align, BlockId, TableGrid};
use crate::table::TableMap;

const CELL_PADDING_X: gpui_kit::Pixels = px(12.);
const CELL_PADDING_Y: gpui_kit::Pixels = px(7.);
const CELL_MIN_WIDTH: gpui_kit::Pixels = px(48.);

pub(crate) struct TableColumnLayout {
    weights: Vec<f32>,
}

impl TableColumnLayout {
    pub(crate) fn from_grid(grid: &TableGrid) -> Self {
        let columns = grid
            .rows
            .iter()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(0)
            .max(grid.column_aligns.len());
        let mut weights = vec![6.0_f32; columns];
        for row in &grid.rows {
            for (index, cell) in row.cells.iter().enumerate() {
                let Some(weight) = weights.get_mut(index) else {
                    continue;
                };
                let width: usize = cell
                    .paragraphs
                    .iter()
                    .map(|paragraph| text_weight(&paragraph.text))
                    .sum();
                *weight = weight.max(width as f32);
            }
        }
        for weight in &mut weights {
            *weight = weight.clamp(6.0, 160.0);
        }
        Self { weights }
    }

    fn weight(&self, column: usize) -> f32 {
        self.weights.get(column).copied().unwrap_or(6.0)
    }

    pub(crate) fn columns(&self) -> usize {
        self.weights.len()
    }
}

fn text_weight(text: &str) -> usize {
    text.chars()
        .map(|character| if character.is_ascii() { 1 } else { 2 })
        .sum()
}

#[derive(Clone)]
pub(crate) struct TableRowRender {
    pub(crate) block: BlockId,
    pub(crate) row_index: usize,
    pub(crate) row_count: usize,
    pub(crate) bottom_gap: bool,
    pub(crate) fingerprint: u64,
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

impl TableBandRender {
    pub(crate) fn leaf_range_len(&self) -> usize {
        self.cells.iter().map(|cell| cell.leaf_range.len()).sum()
    }
}

#[derive(Clone)]
pub(crate) struct TableBandRender {
    pub(crate) block: BlockId,
    pub(crate) width: usize,
    pub(crate) row_count: usize,
    pub(crate) start_row: usize,
    pub(crate) end_row: usize,
    pub(crate) fingerprint: u64,
    pub(crate) cells: Vec<TableBandCell>,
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

pub(crate) fn render_table_row(
    row: &TableRowRender,
    selected_leaves: &[u32],
    render_context: &RenderContext,
    theme: &AppTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = &theme.colors;
    let last = row.cells.len().saturating_sub(1);
    let mut cells = Vec::with_capacity(row.cells.len());
    for (column, cell) in row.cells.iter().enumerate() {
        let selected = selected_leaves
            .iter()
            .any(|leaf| cell.leaf_range.contains(leaf));
        let mut container = div()
            .id(ElementId::NamedInteger(
                "rich-text-table-cell".into(),
                paragraph_key(row.block, row.row_index, column, 0),
            ))
            .flex_basis(px(0.))
            .flex_grow(row.layout.weight(column))
            .flex_shrink(1.)
            .min_w(CELL_MIN_WIDTH)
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
            .relative();
        if selected {
            container = container.child(div().absolute().inset_0().bg(colors.state.selected));
        }
        container = container.children(render_paragraphs(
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
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .role(gpui_kit::Role::Row)
        .aria_row_index(row.row_index)
        .aria_row_count(row.row_count)
        .when(row.bottom_gap, |this| {
            this.pb(render_context.style().paragraph_gap())
        })
        .children(cells)
        .into_any_element()
}

pub(crate) fn render_table_band(
    band: &TableBandRender,
    selected_leaves: &[u32],
    render_context: &RenderContext,
    theme: &AppTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = &theme.colors;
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
        .grid_cols(u16::try_from(band.width).unwrap_or(u16::MAX))
        .w_full();
    for cell in &band.cells {
        let selected = selected_leaves
            .iter()
            .any(|leaf| cell.leaf_range.contains(leaf));
        let mut container = div()
            .id(ElementId::NamedInteger(
                "rich-text-table-cell".into(),
                paragraph_key(band.block, cell.row, cell.column, 0),
            ))
            .relative()
            .role(cell.role)
            .aria_row_index(cell.row)
            .aria_column_index(cell.column)
            .col_span(cell.col_span)
            .row_span(cell.row_span)
            .flex_col()
            .border_1()
            .border_color(colors.border.default)
            .p_2()
            .when(cell.header, |this| this.bg(colors.surface.sunken));
        if selected {
            container = container.child(div().absolute().inset_0().bg(colors.state.selected));
        }
        container = container.children(render_paragraphs(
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
