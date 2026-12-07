use std::ops::Range;

use gpui_kit::base::text::editor_host::{
    BlockNode, FlowPosition, ImageNode, InlineNode, LinkMark, Paragraph, RenderContext, TextMark,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, DefiniteLength, ElementId, InteractiveElement, IntoElement, ParentElement,
    Role, StatefulInteractiveElement, Styled, Window, div,
};
use theme::{AppTheme, ColorTokens, ThemePreference, ThemeRegistry};

use crate::document::{Atom, BlockId, Leaf, Mark, OBJECT_REPLACEMENT, TableGrid};
use crate::table::{TableMap, table_map};

pub(crate) fn render_table(
    grid: &TableGrid,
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
            for (paragraph_index, leaf) in cell.paragraphs.iter().enumerate() {
                paragraphs.push(BlockNode::Paragraph(paragraph_node(
                    leaf,
                    crate::document::leaf_key(block, start + paragraph_index as u32),
                    colors,
                )));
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

fn paragraph_node(leaf: &Leaf, key: u64, colors: &ColorTokens) -> Paragraph {
    let mut paragraph = Paragraph::default();
    let mut remaining = leaf.text.as_str();
    let mut base = 0;
    let mut atom_index = 0;
    loop {
        match remaining.find(OBJECT_REPLACEMENT) {
            Some(index) => {
                let segment = &remaining[..index];
                if !segment.is_empty() {
                    paragraph.push(InlineNode::new(segment.to_string()).marks(marks_in(
                        leaf,
                        base..base + index,
                        colors,
                    )));
                }
                if let Some(atom) = leaf.atoms.get(atom_index) {
                    paragraph.push(InlineNode::image(image_node(atom)));
                } else {
                    paragraph.push(InlineNode::new(OBJECT_REPLACEMENT.to_string()));
                }
                atom_index += 1;
                base += index + OBJECT_REPLACEMENT.len_utf8();
                remaining = &remaining[index + OBJECT_REPLACEMENT.len_utf8()..];
            }
            None => {
                if !remaining.is_empty() {
                    paragraph.push(InlineNode::new(remaining.to_string()).marks(marks_in(
                        leaf,
                        base..base + remaining.len(),
                        colors,
                    )));
                }
                break;
            }
        }
    }
    paragraph.with_leaf_key(key)
}

fn marks_in(
    leaf: &Leaf,
    range: Range<usize>,
    colors: &ColorTokens,
) -> Vec<(Range<usize>, TextMark)> {
    leaf.marks
        .iter()
        .filter_map(|span| {
            let start = span.range.start.max(range.start);
            let end = span.range.end.min(range.end);
            if start >= end {
                return None;
            }
            Some((
                start - range.start..end - range.start,
                text_mark(&span.mark, colors)?,
            ))
        })
        .collect()
}

fn text_mark(mark: &Mark, colors: &ColorTokens) -> Option<TextMark> {
    Some(match mark {
        Mark::Bold => TextMark::default().bold(),
        Mark::Italic => TextMark::default().italic(),
        Mark::Strike => TextMark::default().strikethrough(),
        Mark::Code => TextMark::default().code(),
        Mark::Underline => TextMark::default().underline(),
        Mark::Highlight => TextMark::default().highlight(colors.accent.subtle),
        Mark::Link { href, title } => TextMark::default().link(LinkMark {
            url: href.clone().into(),
            identifier: None,
            title: title.clone().map(Into::into),
        }),
        Mark::Superscript | Mark::Subscript => return None,
    })
}

fn image_node(atom: &Atom) -> ImageNode {
    let mut image = ImageNode::default();
    image.url = atom.src.clone().into();
    image.alt = (!atom.alt.is_empty()).then(|| atom.alt.clone().into());
    image.title = atom.title.clone().map(Into::into);
    image.width = atom
        .width
        .as_deref()
        .and_then(|width| DefiniteLength::try_from(width).ok());
    image.height = atom
        .height
        .as_deref()
        .and_then(|height| DefiniteLength::try_from(height).ok());
    image
}

fn to_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}
