use gpui_kit::base::text::editor_host::{BlockNode, FlowPosition, Paragraph, RenderContext};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div,
};
use theme::{AppTheme, ThemePreference, ThemeRegistry};

use crate::document::{BlockId, TableGrid};
use crate::table::{TableMap, table_map};

pub(crate) fn render_table(
    grid: &TableGrid,
    paragraphs_source: &[Paragraph],
    block: BlockId,
    selected_leaves: &[u32],
    render_context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Ok(map) = table_map(grid) else {
        return div().into_any_element();
    };
    let theme = app_theme(cx);
    let colors = &theme.colors;
    let mut leaf_index = 0u32;
    let mut cells = Vec::new();
    for (row_index, row) in grid.rows.iter().enumerate() {
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let Some(column) = cell_column(&map, row_index, cell_index) else {
                continue;
            };
            let start = leaf_index;
            let count = cell.paragraphs.len() as u32;
            let selected = selected_leaves
                .iter()
                .any(|leaf| *leaf >= start && *leaf < start + count);
            let role = match (cell.header, row_index) {
                (true, 0) => Role::ColumnHeader,
                (true, _) => Role::RowHeader,
                (false, _) => Role::Cell,
            };
            let mut paragraphs = Vec::new();
            for paragraph_index in 0..cell.paragraphs.len() {
                let index = leaf_index as usize + paragraph_index;
                let paragraph = paragraphs_source.get(index).cloned().unwrap_or_default();
                paragraphs.push(BlockNode::Paragraph(paragraph));
            }
            let refs: Vec<&BlockNode> = paragraphs.iter().collect();
            let content: Vec<AnyElement> = refs
                .iter()
                .enumerate()
                .map(|(index, node)| {
                    node.render(
                        index,
                        FlowPosition::at(&refs, index, index + 1 == refs.len()),
                        render_context,
                        window,
                        cx,
                    )
                })
                .collect();
            cells.push(
                div()
                    .id(cell_element_id(block, row_index, column))
                    .relative()
                    .role(role)
                    .aria_row_index(row_index)
                    .aria_column_index(column)
                    .col_span(to_u16(cell.col_span as usize))
                    .row_span(to_u16(cell.row_span as usize))
                    .flex_col()
                    .border_1()
                    .border_color(colors.border.default)
                    .p_2()
                    .when(cell.header, |cell| cell.bg(colors.surface.sunken))
                    .when(selected, |cell| {
                        cell.child(div().absolute().inset_0().bg(colors.state.selected))
                    })
                    .children(content)
                    .into_any_element(),
            );
            leaf_index += count;
        }
    }
    div()
        .id(("rich-text-table", block.0))
        .role(Role::Table)
        .aria_row_count(map.height)
        .aria_column_count(map.width)
        .grid()
        .grid_cols(to_u16(map.width))
        .children(cells)
        .into_any_element()
}

fn cell_element_id(block: BlockId, row: usize, column: usize) -> ElementId {
    ElementId::from(format!("rich-text-cell-{}-{}-{}", block.0, row, column))
}

fn app_theme(cx: &App) -> AppTheme {
    cx.try_global::<AppTheme>().cloned().unwrap_or_else(|| {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    })
}

fn cell_column(map: &TableMap, row: usize, cell: usize) -> Option<usize> {
    if map.width == 0 {
        return None;
    }
    let start = (row * map.width..(row + 1) * map.width)
        .find(|index| map.slots.get(*index) == Some(&(row, cell)))?;
    Some(start - row * map.width)
}

fn to_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}
