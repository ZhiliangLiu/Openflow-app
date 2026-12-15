use std::ops::Range;
use std::sync::Arc;

use html5ever::interface::Attribute;
use markup5ever_rcdom::{Handle, NodeData};

use crate::contracts::EditError;
use crate::document::{
    Align, BlockContent, BlockId, Leaf, Position, Selection, SourceDocument, TableCell, TableGrid,
    TableRow,
};
use crate::editing::Transaction;
use crate::html;

const MAX_TABLE_SPAN: u32 = 1024;
pub(crate) const MAX_TABLE_COLUMNS: usize = 1024;
pub(crate) const MAX_TABLE_SLOTS: usize = 262_144;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableMap {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) slots: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableOperation {
    InsertRowBefore,
    InsertRowAfter,
    DeleteRow,
    InsertColumnBefore,
    InsertColumnAfter,
    DeleteColumn,
    MergeCells,
    SplitCell,
    DeleteTable,
}

#[derive(Clone, Debug)]
pub(crate) enum TabTarget {
    Move(Position),
    Plan(Transaction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellRect {
    pub(crate) top: usize,
    pub(crate) left: usize,
    pub(crate) bottom: usize,
    pub(crate) right: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableLayoutIndex {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) grid_occupancy: Vec<(usize, usize)>,
    pub(crate) cell_rects: Vec<Vec<CellRect>>,
    pub(crate) row_leaf_offsets: Vec<u32>,
    pub(crate) cell_leaf_ranges: Vec<Vec<Range<u32>>>,
    pub(crate) leaf_to_cell: Vec<(usize, usize)>,
}

pub(crate) fn parse_table_html(raw: &str) -> Result<TableGrid, EditError> {
    let nodes = html::parse_fragment_nodes(raw).map_err(|_| refuse("unknown_markup"))?;
    let [root] = nodes.as_slice() else {
        return Err(refuse("unknown_markup"));
    };
    let NodeData::Element { name, attrs, .. } = &root.data else {
        return Err(refuse("unknown_markup"));
    };
    if name.local.as_str() != "table" || !attributes_allowed(&attrs.borrow(), &["style"]) {
        return Err(refuse("unknown_markup"));
    }
    if contains_nested_table(root) {
        return Err(refuse("nested_table"));
    }
    let mut rows = Vec::new();
    for child in root.children.borrow().iter() {
        if is_ignorable(child) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return Err(refuse("unknown_markup"));
        };
        match name.local.as_str() {
            "colgroup" => {
                if !attributes_allowed(&attrs.borrow(), &[]) {
                    return Err(refuse("unknown_markup"));
                }
                parse_colgroup(child)?;
            }
            "thead" | "tbody" => {
                if !attributes_allowed(&attrs.borrow(), &[]) {
                    return Err(refuse("unknown_markup"));
                }
                for row in child.children.borrow().iter() {
                    if is_ignorable(row) {
                        continue;
                    }
                    let NodeData::Element { name, attrs, .. } = &row.data else {
                        return Err(refuse("unknown_markup"));
                    };
                    if name.local.as_str() != "tr" || !attributes_allowed(&attrs.borrow(), &[]) {
                        return Err(refuse("unknown_markup"));
                    }
                    rows.push(parse_row(row)?);
                }
            }
            "tr" => {
                if !attributes_allowed(&attrs.borrow(), &[]) {
                    return Err(refuse("unknown_markup"));
                }
                rows.push(parse_row(child)?);
            }
            _ => return Err(refuse("unknown_markup")),
        }
    }
    let column_aligns = rows
        .first()
        .map(|row| row.cells.iter().map(|cell| cell.align).collect())
        .unwrap_or_default();
    let grid = TableGrid::from_rows(rows, column_aligns);
    table_map(&grid).map_err(|_| refuse("invalid_layout"))?;
    Ok(grid)
}

pub(crate) fn write_table_html(grid: &TableGrid) -> Result<String, EditError> {
    let map = table_map(grid).map_err(|_| EditError::UnsupportedStructure)?;
    let rects = cell_rects(grid, &map);
    let mut widths = vec![None; map.width];
    for (row_index, row) in grid.rows.iter().enumerate() {
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let Some(rect) = rects[row_index][cell_index] else {
                continue;
            };
            let Some(cell_widths) = &cell.col_widths else {
                continue;
            };
            for (offset, width) in cell_widths.iter().enumerate() {
                let column = rect.left + offset;
                if column < widths.len() && widths[column].is_none() {
                    widths[column] = Some(*width);
                }
            }
        }
    }
    let mut output = format!(
        "<table style=\"min-width: {}px\"><colgroup>",
        map.width * 25
    );
    for width in widths {
        match width {
            Some(width) => output.push_str(&format!("<col style=\"width: {width}px\">")),
            None => output.push_str("<col style=\"min-width: 25px\">"),
        }
    }
    output.push_str("</colgroup><tbody>");
    for row in &grid.rows {
        output.push_str("<tr>");
        for cell in &row.cells {
            output.push_str(if cell.header { "<th" } else { "<td" });
            output.push_str(&format!(
                " colspan=\"{}\" rowspan=\"{}\"",
                cell.col_span, cell.row_span
            ));
            if let Some(widths) = &cell.col_widths {
                output.push_str(" colwidth=\"");
                for (index, width) in widths.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    output.push_str(&width.to_string());
                }
                output.push('"');
            }
            if let Some(align) = cell.align {
                output.push_str(&format!(" style=\"text-align: {}\"", align_name(align)));
            }
            output.push('>');
            for paragraph in &cell.paragraphs {
                output.push_str("<p>");
                output.push_str(&html::write_leaf_html(paragraph));
                output.push_str("</p>");
            }
            output.push_str(if cell.header { "</th>" } else { "</td>" });
        }
        output.push_str("</tr>");
    }
    output.push_str("</tbody></table>");
    Ok(output)
}

pub(crate) fn build_table_layout_index(grid: &TableGrid) -> Result<TableLayoutIndex, EditError> {
    let height = grid.rows.len();
    let mut slots: Vec<Vec<Option<(usize, usize)>>> = Vec::with_capacity(height);
    let mut cell_rects: Vec<Vec<CellRect>> = Vec::with_capacity(height);
    let mut row_leaf_offsets: Vec<u32> = Vec::with_capacity(height + 1);
    let mut cell_leaf_ranges: Vec<Vec<Range<u32>>> = Vec::with_capacity(height);
    let mut leaf_to_cell: Vec<(usize, usize)> = Vec::new();
    let mut current_leaf = 0u32;
    for (row_index, row) in grid.rows.iter().enumerate() {
        row_leaf_offsets.push(current_leaf);
        if slots.len() <= row_index {
            slots.resize_with(row_index + 1, Vec::new);
        }
        let mut column = 0usize;
        let mut row_rects = Vec::with_capacity(row.cells.len());
        let mut row_ranges = Vec::with_capacity(row.cells.len());
        for (cell_index, cell) in row.cells.iter().enumerate() {
            if cell.col_span == 0
                || cell.row_span == 0
                || cell.col_span > MAX_TABLE_SPAN
                || cell.row_span > MAX_TABLE_SPAN
            {
                return Err(EditError::InvalidEdit);
            }
            let col_span = cell.col_span as usize;
            let row_span = cell.row_span as usize;
            let bottom = row_index
                .checked_add(row_span)
                .ok_or(EditError::InvalidEdit)?;
            if bottom > height {
                return Err(EditError::InvalidEdit);
            }
            while slots
                .get(row_index)
                .and_then(|row_slots| row_slots.get(column))
                .is_some_and(Option::is_some)
            {
                column = column.checked_add(1).ok_or(EditError::InvalidEdit)?;
            }
            let end = column.checked_add(col_span).ok_or(EditError::InvalidEdit)?;
            if end > MAX_TABLE_COLUMNS
                || height
                    .checked_mul(end)
                    .is_none_or(|total| total > MAX_TABLE_SLOTS)
            {
                return Err(EditError::InvalidEdit);
            }
            while slots.len() < bottom {
                slots.push(Vec::new());
            }
            for row_slots in slots.iter_mut().skip(row_index).take(row_span) {
                if row_slots.len() < end {
                    row_slots.resize(end, None);
                }
                for slot in row_slots.iter_mut().take(end).skip(column) {
                    if slot.is_some() {
                        return Err(EditError::InvalidEdit);
                    }
                    *slot = Some((row_index, cell_index));
                }
            }
            row_rects.push(CellRect {
                top: row_index,
                left: column,
                bottom,
                right: end,
            });
            let leaf_count =
                u32::try_from(cell.paragraphs.len()).map_err(|_| EditError::InvalidEdit)?;
            let next_leaf = current_leaf
                .checked_add(leaf_count)
                .ok_or(EditError::InvalidEdit)?;
            row_ranges.push(current_leaf..next_leaf);
            for _ in 0..cell.paragraphs.len() {
                leaf_to_cell.push((row_index, cell_index));
            }
            current_leaf = next_leaf;
            column = end;
        }
        cell_rects.push(row_rects);
        cell_leaf_ranges.push(row_ranges);
    }
    row_leaf_offsets.push(current_leaf);
    let width = slots.iter().map(Vec::len).max().unwrap_or(0);
    let total_slots = width.checked_mul(height).ok_or(EditError::InvalidEdit)?;
    if slots
        .iter()
        .any(|row| row.len() != width || row.iter().any(Option::is_none))
    {
        return Err(EditError::InvalidEdit);
    }
    let mut grid_occupancy = Vec::with_capacity(total_slots);
    for row in slots {
        for slot in row {
            grid_occupancy.push(slot.ok_or(EditError::InvalidEdit)?);
        }
    }
    Ok(TableLayoutIndex {
        width,
        height,
        grid_occupancy,
        cell_rects,
        row_leaf_offsets,
        cell_leaf_ranges,
        leaf_to_cell,
    })
}

pub(crate) fn table_map(grid: &TableGrid) -> Result<TableMap, EditError> {
    let index = grid.layout_index()?;
    Ok(TableMap {
        width: index.width,
        height: index.height,
        slots: index.grid_occupancy.clone(),
    })
}

pub(crate) fn cell_selection(
    document: &SourceDocument,
    selection: &Selection,
) -> Option<(BlockId, Vec<u32>)> {
    if selection.is_collapsed() {
        return None;
    }
    let (_, block, grid) = table_of(document, selection)?;
    let index = grid.layout_index().ok()?;
    let &(anchor_row, anchor_cell) = index.leaf_to_cell.get(selection.anchor.leaf as usize)?;
    let &(head_row, head_cell) = index.leaf_to_cell.get(selection.head.leaf as usize)?;
    if (anchor_row, anchor_cell) == (head_row, head_cell) {
        return None;
    }
    let anchor_rect = *index.cell_rects.get(anchor_row)?.get(anchor_cell)?;
    let head_rect = *index.cell_rects.get(head_row)?.get(head_cell)?;
    let rect = expand_rect_indexed(&index, union_rect(anchor_rect, head_rect));
    let mut leaves = Vec::new();
    for row_index in rect.top..rect.bottom {
        let Some(row_rects) = index.cell_rects.get(row_index) else {
            continue;
        };
        let Some(row_ranges) = index.cell_leaf_ranges.get(row_index) else {
            continue;
        };
        let start_cell = row_rects.partition_point(|cell_rect| cell_rect.left < rect.left);
        for cell_index in start_cell..row_rects.len() {
            let Some(&cell_rect) = row_rects.get(cell_index) else {
                break;
            };
            if cell_rect.left >= rect.right {
                break;
            }
            if contains_rect(rect, cell_rect)
                && let Some(range) = row_ranges.get(cell_index)
            {
                leaves.extend(range.clone());
            }
        }
    }
    Some((block.id, leaves))
}

pub(crate) fn tab_target(
    document: &SourceDocument,
    selection: &Selection,
    forward: bool,
) -> Option<TabTarget> {
    let (_, block, grid) = table_of(document, selection)?;
    let (row, cell) = cell_of_leaf(grid, selection.head.leaf)?;
    let target = if forward {
        if cell + 1 < grid.rows.get(row)?.cells.len() {
            Some((row, cell + 1))
        } else {
            grid.rows
                .iter()
                .enumerate()
                .skip(row + 1)
                .find_map(|(row_index, row)| (!row.cells.is_empty()).then_some((row_index, 0)))
        }
    } else if cell > 0 {
        Some((row, cell - 1))
    } else {
        grid.rows
            .iter()
            .enumerate()
            .take(row)
            .rev()
            .find_map(|(row_index, row)| {
                row.cells.len().checked_sub(1).map(|cell| (row_index, cell))
            })
    };
    match target {
        Some((row, cell)) => Some(TabTarget::Move(Position {
            block: block.id,
            leaf: cell_first_leaf(grid, row, cell),
            offset: 0,
        })),
        None if forward => {
            plan_table_operation(document, selection, TableOperation::InsertRowAfter)
                .ok()
                .map(TabTarget::Plan)
        }
        None => None,
    }
}

pub(crate) fn plan_table_operation(
    document: &SourceDocument,
    selection: &Selection,
    operation: TableOperation,
) -> Result<Transaction, EditError> {
    let (index, block, grid) = table_of(document, selection).ok_or(EditError::InvalidEdit)?;
    let map = table_map(grid).map_err(|_| EditError::InvalidEdit)?;
    if matches!(operation, TableOperation::DeleteTable) {
        tracing::trace!(
            operation = operation_name(operation),
            rows = map.height,
            columns = map.width,
            "rich text table edit"
        );
        return Ok(Transaction {
            at: index,
            removed: vec![block.clone()],
            inserted: vec![block.with_content(BlockContent::Paragraph(Leaf::default()))],
            extra_splices: Vec::new(),
            selection_before: *selection,
            selection_after: Selection::caret(Position {
                block: block.id,
                leaf: 0,
                offset: 0,
            }),
        });
    }
    let rects = cell_rects(grid, &map);
    let head_cell = cell_of_leaf(grid, selection.head.leaf).ok_or(EditError::InvalidEdit)?;
    let head_rect = rects
        .get(head_cell.0)
        .and_then(|row| row.get(head_cell.1))
        .copied()
        .flatten()
        .ok_or(EditError::InvalidEdit)?;
    let selection_rect = selection_rect(grid, &map, &rects, selection);
    let mut result = grid.clone();
    let (caret_cell, caret_slot) = match operation {
        TableOperation::InsertRowBefore => {
            let at = head_rect.top;
            insert_row(&mut result, &map, at)?;
            (Some((at, 0)), None)
        }
        TableOperation::InsertRowAfter => {
            let at = head_rect.bottom;
            insert_row(&mut result, &map, at)?;
            (Some((at, 0)), None)
        }
        TableOperation::DeleteRow => {
            let rect = selection_rect.ok_or(EditError::InvalidEdit)?;
            if rect.top == 0 && rect.bottom >= map.height {
                return plan_table_operation(document, selection, TableOperation::DeleteTable);
            }
            delete_rows(&mut result, &rects, rect.top, rect.bottom.saturating_sub(1))?;
            (
                None,
                Some((rect.top.min(result.rows.len().saturating_sub(1)), 0)),
            )
        }
        TableOperation::InsertColumnBefore => {
            let at = head_rect.left;
            insert_column(&mut result, &map, &rects, at)?;
            (None, Some((head_rect.top, head_rect.left + 1)))
        }
        TableOperation::InsertColumnAfter => {
            let at = head_rect.right;
            insert_column(&mut result, &map, &rects, at)?;
            (None, Some((head_rect.top, head_rect.left)))
        }
        TableOperation::DeleteColumn => {
            let rect = selection_rect.ok_or(EditError::InvalidEdit)?;
            if rect.left == 0 && rect.right >= map.width {
                return plan_table_operation(document, selection, TableOperation::DeleteTable);
            }
            delete_columns(&mut result, &map, &rects, rect.left, rect.right)?;
            let width = map.width - (rect.right - rect.left);
            (
                None,
                Some((rect.top, rect.left.min(width.saturating_sub(1)))),
            )
        }
        TableOperation::MergeCells => {
            cell_selection(document, selection).ok_or(EditError::InvalidEdit)?;
            let anchor = cell_of_leaf(grid, selection.anchor.leaf).ok_or(EditError::InvalidEdit)?;
            let head = cell_of_leaf(grid, selection.head.leaf).ok_or(EditError::InvalidEdit)?;
            let anchor_rect = rects[anchor.0][anchor.1].ok_or(EditError::InvalidEdit)?;
            let head_rect = rects[head.0][head.1].ok_or(EditError::InvalidEdit)?;
            let rect = union_rect(anchor_rect, head_rect);
            if rect_has_partial_cover(&rects, rect) {
                return Err(EditError::InvalidEdit);
            }
            merge_cells(&mut result, &map, &rects, rect)?;
            (None, Some((rect.top, rect.left)))
        }
        TableOperation::SplitCell => {
            split_cell(&mut result, &rects, head_cell.0, head_cell.1)?;
            (None, Some((head_rect.top, head_rect.left)))
        }
        TableOperation::DeleteTable => return Err(EditError::InvalidEdit),
    };
    result.invalidate_layout_cache();
    let result_map = table_map(&result)?;
    tracing::trace!(
        operation = operation_name(operation),
        rows = result_map.height,
        columns = result_map.width,
        "rich text table edit"
    );
    let selection_after = caret_cell
        .and_then(|(row, cell)| cell_caret(&result, block.id, row, cell))
        .or_else(|| caret_slot.and_then(|slot| caret_in_slot(&result, &result_map, block.id, slot)))
        .ok_or(EditError::InvalidEdit)?;
    Ok(Transaction {
        at: index,
        removed: vec![block.clone()],
        inserted: vec![block.with_content(BlockContent::Table(result))],
        extra_splices: Vec::new(),
        selection_before: *selection,
        selection_after,
    })
}

fn parse_colgroup(node: &Handle) -> Result<(), EditError> {
    for child in node.children.borrow().iter() {
        if is_ignorable(child) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return Err(refuse("unknown_markup"));
        };
        if name.local.as_str() != "col" || !attributes_allowed(&attrs.borrow(), &["style"]) {
            return Err(refuse("unknown_markup"));
        }
    }
    Ok(())
}

fn parse_row(node: &Handle) -> Result<TableRow, EditError> {
    let mut cells = Vec::new();
    for child in node.children.borrow().iter() {
        if is_ignorable(child) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return Err(refuse("unknown_markup"));
        };
        match name.local.as_str() {
            "th" => cells.push(parse_cell(child, true, &attrs.borrow())?),
            "td" => cells.push(parse_cell(child, false, &attrs.borrow())?),
            _ => return Err(refuse("unknown_markup")),
        }
    }
    Ok(TableRow::new(cells))
}

fn parse_cell(node: &Handle, header: bool, attrs: &[Attribute]) -> Result<TableCell, EditError> {
    let mut row_span = 1;
    let mut col_span = 1;
    let mut col_widths = None;
    let mut align = None;
    for attribute in attrs {
        match attribute.name.local.as_str() {
            "colspan" => col_span = parse_span(attribute.value.as_ref())?,
            "rowspan" => row_span = parse_span(attribute.value.as_ref())?,
            "colwidth" => {
                col_widths = Some(parse_col_widths(attribute.value.as_ref())?);
            }
            "style" => align = parse_align(attribute.value.as_ref())?,
            _ => return Err(refuse("unknown_markup")),
        }
    }
    Ok(TableCell {
        header,
        row_span,
        col_span,
        col_widths,
        align,
        paragraphs: parse_cell_content(node)?,
    })
}

fn parse_span(value: &str) -> Result<u32, EditError> {
    match value.parse::<u32>() {
        Ok(span) if (1..=MAX_TABLE_SPAN).contains(&span) => Ok(span),
        _ => Err(refuse("unknown_markup")),
    }
}

fn parse_col_widths(value: &str) -> Result<Vec<u32>, EditError> {
    let mut widths = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(refuse("unknown_markup"));
        }
        match part.parse::<u32>() {
            Ok(width) => widths.push(width),
            Err(_) => return Err(refuse("unknown_markup")),
        }
    }
    if widths.is_empty() {
        return Err(refuse("unknown_markup"));
    }
    Ok(widths)
}

fn parse_align(style: &str) -> Result<Option<Align>, EditError> {
    let mut align = None;
    for declaration in style.split(';') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }
        let Some((property, value)) = declaration.split_once(':') else {
            return Err(refuse("unknown_markup"));
        };
        if property.trim() != "text-align" {
            return Err(refuse("unknown_markup"));
        }
        align = Some(match value.trim() {
            "left" => Align::Left,
            "center" => Align::Center,
            "right" => Align::Right,
            "justify" => Align::Justify,
            _ => return Err(refuse("unknown_markup")),
        });
    }
    Ok(align)
}

fn parse_cell_content(node: &Handle) -> Result<Vec<Leaf>, EditError> {
    let children = node.children.borrow().clone();
    let only_paragraphs = children.iter().all(|child| {
        is_ignorable(child)
            || matches!(&child.data, NodeData::Element { name, .. } if name.local.as_str() == "p")
    });
    if only_paragraphs {
        let mut paragraphs = Vec::new();
        for child in &children {
            if is_ignorable(child) {
                continue;
            }
            paragraphs
                .push(html::leaf_from_element(child).ok_or_else(|| refuse("unknown_markup"))?);
        }
        if paragraphs.is_empty() {
            paragraphs.push(Leaf::default());
        }
        Ok(paragraphs)
    } else {
        let leaf = html::leaf_from_element(node).ok_or_else(|| refuse("unknown_markup"))?;
        Ok(vec![leaf])
    }
}

fn is_ignorable(node: &Handle) -> bool {
    match &node.data {
        NodeData::Text { contents } => contents.borrow().trim().is_empty(),
        NodeData::Comment { .. } => true,
        _ => false,
    }
}

fn attributes_allowed(attrs: &[Attribute], allowed: &[&str]) -> bool {
    attrs
        .iter()
        .all(|attribute| allowed.contains(&attribute.name.local.as_str()))
}

fn contains_nested_table(node: &Handle) -> bool {
    node.children.borrow().iter().any(|child| {
        matches!(&child.data, NodeData::Element { name, .. } if name.local.as_str() == "table")
            || contains_nested_table(child)
    })
}

fn refuse(reason: &str) -> EditError {
    tracing::debug!(reason, "rich text table refused");
    EditError::UnsupportedStructure
}

fn align_name(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "justify",
    }
}

fn table_of<'a>(
    document: &'a SourceDocument,
    selection: &Selection,
) -> Option<(usize, &'a crate::document::Block, &'a TableGrid)> {
    if selection.anchor.block != selection.head.block {
        return None;
    }
    let index = document.index_of(selection.head.block)?;
    let block = document.blocks.get(index)?;
    let BlockContent::Table(grid) = block.content() else {
        return None;
    };
    Some((index, block, grid))
}

fn cell_of_leaf(grid: &TableGrid, leaf: u32) -> Option<(usize, usize)> {
    let mut current = 0u32;
    for (row_index, row) in grid.rows.iter().enumerate() {
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let end = current + cell.paragraphs.len() as u32;
            if leaf >= current && leaf < end {
                return Some((row_index, cell_index));
            }
            current = end;
        }
    }
    None
}

fn cell_first_leaf(grid: &TableGrid, row: usize, cell: usize) -> u32 {
    let mut current = 0u32;
    for (row_index, table_row) in grid.rows.iter().enumerate() {
        for (cell_index, table_cell) in table_row.cells.iter().enumerate() {
            if row_index == row && cell_index == cell {
                return current;
            }
            current += table_cell.paragraphs.len() as u32;
        }
    }
    current
}

fn cell_rects(grid: &TableGrid, map: &TableMap) -> Vec<Vec<Option<CellRect>>> {
    grid.rows
        .iter()
        .enumerate()
        .map(|(row_index, row)| {
            row.cells
                .iter()
                .enumerate()
                .map(|(cell_index, _)| cell_rect(grid, map, row_index, cell_index))
                .collect()
        })
        .collect()
}

fn cell_rect(grid: &TableGrid, map: &TableMap, row: usize, cell: usize) -> Option<CellRect> {
    if map.width == 0 {
        return None;
    }
    let start = (row * map.width..(row + 1) * map.width)
        .find(|index| map.slots.get(*index) == Some(&(row, cell)))?;
    let left = start - row * map.width;
    let table_cell = grid.rows.get(row)?.cells.get(cell)?;
    Some(CellRect {
        top: row,
        left,
        bottom: row + table_cell.row_span as usize,
        right: left + table_cell.col_span as usize,
    })
}

fn slot_cell(map: &TableMap, row: usize, column: usize) -> Option<(usize, usize)> {
    map.slots.get(row * map.width + column).copied()
}

fn cell_at_slot(
    grid: &TableGrid,
    map: &TableMap,
    row: usize,
    column: usize,
) -> Option<(usize, usize)> {
    let (cell_row, cell_index) = slot_cell(map, row, column)?;
    grid.rows.get(cell_row)?.cells.get(cell_index)?;
    Some((cell_row, cell_index))
}

fn union_rect(left: CellRect, right: CellRect) -> CellRect {
    CellRect {
        top: left.top.min(right.top),
        left: left.left.min(right.left),
        bottom: left.bottom.max(right.bottom),
        right: left.right.max(right.right),
    }
}

fn contains_rect(outer: CellRect, inner: CellRect) -> bool {
    outer.top <= inner.top
        && outer.left <= inner.left
        && outer.bottom >= inner.bottom
        && outer.right >= inner.right
}

fn intersects_rect(left: CellRect, right: CellRect) -> bool {
    left.left < right.right
        && right.left < left.right
        && left.top < right.bottom
        && right.top < left.bottom
}

fn expand_rect_indexed(index: &TableLayoutIndex, initial: CellRect) -> CellRect {
    let mut current = initial;
    if index.width == 0 || index.height == 0 {
        return current;
    }
    let mut strips = Vec::new();
    if current.top < current.bottom && current.left < current.right {
        strips.push(CellRect {
            top: current.top,
            left: current.left,
            bottom: current.top + 1,
            right: current.right,
        });
        if current.bottom > current.top + 1 {
            strips.push(CellRect {
                top: current.bottom - 1,
                left: current.left,
                bottom: current.bottom,
                right: current.right,
            });
        }
        if current.bottom > current.top + 2 {
            strips.push(CellRect {
                top: current.top + 1,
                left: current.left,
                bottom: current.bottom - 1,
                right: current.left + 1,
            });
            if current.right > current.left + 1 {
                strips.push(CellRect {
                    top: current.top + 1,
                    left: current.right - 1,
                    bottom: current.bottom - 1,
                    right: current.right,
                });
            }
        }
    }
    while let Some(strip) = strips.pop() {
        for row in strip.top..strip.bottom {
            for column in strip.left..strip.right {
                let Some(&(cell_row, cell_index)) =
                    index.grid_occupancy.get(row * index.width + column)
                else {
                    continue;
                };
                let Some(&rect) = index
                    .cell_rects
                    .get(cell_row)
                    .and_then(|cells| cells.get(cell_index))
                else {
                    continue;
                };
                let expanded = union_rect(current, rect);
                if expanded != current {
                    if expanded.top < current.top {
                        strips.push(CellRect {
                            top: expanded.top,
                            left: expanded.left,
                            bottom: current.top,
                            right: expanded.right,
                        });
                    }
                    if expanded.bottom > current.bottom {
                        strips.push(CellRect {
                            top: current.bottom,
                            left: expanded.left,
                            bottom: expanded.bottom,
                            right: expanded.right,
                        });
                    }
                    if expanded.left < current.left {
                        strips.push(CellRect {
                            top: current.top,
                            left: expanded.left,
                            bottom: current.bottom,
                            right: current.left,
                        });
                    }
                    if expanded.right > current.right {
                        strips.push(CellRect {
                            top: current.top,
                            left: current.right,
                            bottom: current.bottom,
                            right: expanded.right,
                        });
                    }
                    current = expanded;
                }
            }
        }
    }
    current
}

fn expand_rect(grid: &TableGrid, map: &TableMap, rect: CellRect) -> CellRect {
    if let Ok(index) = grid.layout_index() {
        return expand_rect_indexed(&index, rect);
    }
    let mut current = rect;
    loop {
        let mut expanded = current;
        for (row_index, row) in grid.rows.iter().enumerate() {
            for (cell_index, _) in row.cells.iter().enumerate() {
                let Some(cell_rect) = cell_rect(grid, map, row_index, cell_index) else {
                    continue;
                };
                if intersects_rect(current, cell_rect) {
                    expanded = union_rect(expanded, cell_rect);
                }
            }
        }
        if expanded == current {
            return current;
        }
        current = expanded;
    }
}

fn rect_has_partial_cover(rects: &[Vec<Option<CellRect>>], rect: CellRect) -> bool {
    rects.iter().any(|row| {
        row.iter().any(|cell_rect| {
            let Some(cell_rect) = cell_rect else {
                return false;
            };
            intersects_rect(rect, *cell_rect) && !contains_rect(rect, *cell_rect)
        })
    })
}

fn selection_rect(
    grid: &TableGrid,
    map: &TableMap,
    rects: &[Vec<Option<CellRect>>],
    selection: &Selection,
) -> Option<CellRect> {
    let anchor = cell_of_leaf(grid, selection.anchor.leaf)?;
    let head = cell_of_leaf(grid, selection.head.leaf)?;
    let anchor_rect = rects.get(anchor.0)?.get(anchor.1)?.as_ref().copied()?;
    let head_rect = rects.get(head.0)?.get(head.1)?.as_ref().copied()?;
    Some(expand_rect(grid, map, union_rect(anchor_rect, head_rect)))
}

fn cell_caret(grid: &TableGrid, block: BlockId, row: usize, cell: usize) -> Option<Selection> {
    grid.rows.get(row)?.cells.get(cell)?;
    Some(Selection::caret(Position {
        block,
        leaf: cell_first_leaf(grid, row, cell),
        offset: 0,
    }))
}

fn caret_in_slot(
    grid: &TableGrid,
    map: &TableMap,
    block: BlockId,
    (row, column): (usize, usize),
) -> Option<Selection> {
    let (cell_row, cell_index) = slot_cell(map, row, column)?;
    cell_caret(grid, block, cell_row, cell_index)
}

fn insert_row(grid: &mut TableGrid, map: &TableMap, at: usize) -> Result<(), EditError> {
    if at > grid.rows.len() {
        return Err(EditError::InvalidEdit);
    }
    let reference = at.saturating_sub(1);
    let mut cells = Vec::new();
    let mut column = 0;
    while column < map.width {
        if at > 0 && at < map.height {
            let above = slot_cell(map, at - 1, column);
            let below = slot_cell(map, at, column);
            if above.is_some() && above == below {
                let (cell_row, cell_index) = above.ok_or(EditError::InvalidEdit)?;
                let cell = grid
                    .row_mut(cell_row)
                    .and_then(|row| row.cells.get_mut(cell_index))
                    .ok_or(EditError::InvalidEdit)?;
                cell.row_span = cell.row_span.checked_add(1).ok_or(EditError::InvalidEdit)?;
                column += cell.col_span as usize;
                continue;
            }
        }
        let header = slot_cell(map, reference, column)
            .and_then(|(cell_row, cell_index)| {
                grid.rows
                    .get(cell_row)
                    .and_then(|row| row.cells.get(cell_index))
            })
            .is_some_and(|cell| cell.header);
        cells.push(TableCell {
            header,
            row_span: 1,
            col_span: 1,
            col_widths: None,
            align: grid.column_aligns.get(column).copied().flatten(),
            paragraphs: vec![Leaf::default()],
        });
        column += 1;
    }
    grid.rows.insert(at, Arc::new(TableRow::new(cells)));
    Ok(())
}

fn insert_column(
    grid: &mut TableGrid,
    map: &TableMap,
    rects: &[Vec<Option<CellRect>>],
    at: usize,
) -> Result<(), EditError> {
    if at > map.width {
        return Err(EditError::InvalidEdit);
    }
    grid.column_aligns.resize(map.width, None);
    for row_index in 0..grid.rows.len() {
        if at > 0 && at < map.width {
            let left = slot_cell(map, row_index, at - 1);
            let right = slot_cell(map, row_index, at);
            if left.is_some() && left == right {
                let (cell_row, cell_index) = left.ok_or(EditError::InvalidEdit)?;
                if cell_row == row_index {
                    let cell = grid
                        .row_mut(cell_row)
                        .and_then(|row| row.cells.get_mut(cell_index))
                        .ok_or(EditError::InvalidEdit)?;
                    cell.col_span = cell.col_span.checked_add(1).ok_or(EditError::InvalidEdit)?;
                    cell.col_widths = None;
                }
                continue;
            }
        }
        let reference = at.saturating_sub(1);
        let header = cell_at_slot(grid, map, row_index, reference)
            .and_then(|(cell_row, cell_index)| {
                grid.rows
                    .get(cell_row)
                    .and_then(|row| row.cells.get(cell_index))
            })
            .is_some_and(|cell| cell.header);
        let position = rects[row_index]
            .iter()
            .enumerate()
            .filter(|(_, rect)| rect.is_some_and(|rect| rect.left < at))
            .count();
        grid.row_mut(row_index)
            .ok_or(EditError::InvalidEdit)?
            .cells
            .insert(
                position,
                TableCell {
                    header,
                    row_span: 1,
                    col_span: 1,
                    col_widths: None,
                    align: None,
                    paragraphs: vec![Leaf::default()],
                },
            );
    }
    let position = at.min(grid.column_aligns.len());
    grid.column_aligns.insert(position, None);
    Ok(())
}

fn delete_rows(
    grid: &mut TableGrid,
    rects: &[Vec<Option<CellRect>>],
    top: usize,
    bottom: usize,
) -> Result<(), EditError> {
    let mut rows = Vec::new();
    let mut moved = Vec::new();
    for (row_index, row) in grid.rows.iter().enumerate() {
        if row_index >= top && row_index <= bottom {
            for (cell_index, cell) in row.cells.iter().enumerate() {
                let rect = rects
                    .get(row_index)
                    .and_then(|row| row.get(cell_index))
                    .copied()
                    .flatten()
                    .ok_or(EditError::InvalidEdit)?;
                if rect.bottom > bottom + 1 {
                    moved.push((
                        rect.left,
                        TableCell {
                            row_span: (rect.bottom - bottom - 1) as u32,
                            ..cell.clone()
                        },
                    ));
                }
            }
            continue;
        }
        let mut cells = Vec::new();
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let rect = rects
                .get(row_index)
                .and_then(|row| row.get(cell_index))
                .copied()
                .flatten()
                .ok_or(EditError::InvalidEdit)?;
            if rect.top < top && rect.bottom > bottom + 1 {
                let mut cell = cell.clone();
                cell.row_span = (cell.row_span as usize - (bottom - top + 1)) as u32;
                cells.push(cell);
            } else if rect.top < top && rect.bottom > top {
                let mut cell = cell.clone();
                cell.row_span = (top - rect.top) as u32;
                cells.push(cell);
            } else {
                cells.push(cell.clone());
            }
        }
        rows.push(Arc::new(TableRow::new(cells)));
    }
    if !moved.is_empty() {
        let target = Arc::make_mut(rows.get_mut(top).ok_or(EditError::InvalidEdit)?);
        let mut merged: Vec<(usize, TableCell)> = rects
            .get(bottom + 1)
            .ok_or(EditError::InvalidEdit)?
            .iter()
            .enumerate()
            .filter_map(|(cell_index, rect)| {
                grid.rows
                    .get(bottom + 1)
                    .and_then(|row| row.cells.get(cell_index))
                    .zip(rect.map(|rect| rect.left))
            })
            .map(|(cell, column)| (column, cell.clone()))
            .collect();
        merged.extend(moved);
        merged.sort_by_key(|(column, _)| *column);
        target.cells = merged.into_iter().map(|(_, cell)| cell).collect();
    }
    grid.rows = rows;
    Ok(())
}

fn delete_columns(
    grid: &mut TableGrid,
    map: &TableMap,
    rects: &[Vec<Option<CellRect>>],
    left: usize,
    right: usize,
) -> Result<(), EditError> {
    grid.column_aligns.resize(map.width, None);
    grid.column_aligns.drain(left..right);
    for row_index in 0..grid.rows.len() {
        let mut cells = Vec::new();
        for (cell_index, cell) in grid.rows[row_index].cells.iter().enumerate() {
            let rect = rects
                .get(row_index)
                .and_then(|row| row.get(cell_index))
                .copied()
                .flatten()
                .ok_or(EditError::InvalidEdit)?;
            if rect.left >= left && rect.right <= right {
                continue;
            }
            let overlap_start = rect.left.max(left);
            let overlap_end = rect.right.min(right);
            if overlap_start >= overlap_end {
                cells.push(cell.clone());
                continue;
            }
            let mut cell = cell.clone();
            let removed = overlap_end - overlap_start;
            cell.col_span = (rect.right - rect.left - removed) as u32;
            if let Some(widths) = &mut cell.col_widths {
                let start = overlap_start - rect.left;
                let end = overlap_end - rect.left;
                if start < widths.len() {
                    widths.drain(start..end.min(widths.len()));
                }
                if widths.is_empty() {
                    cell.col_widths = None;
                }
            }
            cells.push(cell);
        }
        grid.row_mut(row_index).ok_or(EditError::InvalidEdit)?.cells = cells;
    }
    Ok(())
}

fn merge_cells(
    grid: &mut TableGrid,
    map: &TableMap,
    rects: &[Vec<Option<CellRect>>],
    rect: CellRect,
) -> Result<(), EditError> {
    let (target_row, target_cell) =
        cell_at_slot(grid, map, rect.top, rect.left).ok_or(EditError::InvalidEdit)?;
    let target = grid
        .rows
        .get(target_row)
        .and_then(|row| row.cells.get(target_cell))
        .cloned()
        .ok_or(EditError::InvalidEdit)?;
    let mut paragraphs = Vec::new();
    for (row_index, row) in grid.rows.iter().enumerate() {
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let Some(cell_rect) = rects
                .get(row_index)
                .and_then(|row| row.get(cell_index))
                .copied()
                .flatten()
            else {
                continue;
            };
            if contains_rect(rect, cell_rect) {
                paragraphs.extend(
                    cell.paragraphs
                        .iter()
                        .filter(|paragraph| !paragraph.is_empty())
                        .cloned(),
                );
            }
        }
    }
    if paragraphs.is_empty() {
        paragraphs.push(Leaf::default());
    }
    let mut widths = Vec::new();
    let mut complete = true;
    for column in rect.left..rect.right {
        let width = cell_at_slot(grid, map, rect.top, column).and_then(|(cell_row, cell_index)| {
            let cell_rect = rects.get(cell_row)?.get(cell_index)?.as_ref()?;
            let offset = column.checked_sub(cell_rect.left)?;
            grid.rows
                .get(cell_row)?
                .cells
                .get(cell_index)?
                .col_widths
                .as_ref()?
                .get(offset)
                .copied()
        });
        match width {
            Some(width) => widths.push(width),
            None => {
                complete = false;
                break;
            }
        }
    }
    let merged = TableCell {
        row_span: (rect.bottom - rect.top) as u32,
        col_span: (rect.right - rect.left) as u32,
        col_widths: complete.then_some(widths),
        paragraphs,
        ..target
    };
    for row_index in 0..grid.rows.len() {
        let mut cells = Vec::new();
        for (cell_index, cell) in grid.rows[row_index].cells.iter().enumerate() {
            if row_index == target_row && cell_index == target_cell {
                cells.push(merged.clone());
                continue;
            }
            let Some(cell_rect) = rects
                .get(row_index)
                .and_then(|row| row.get(cell_index))
                .copied()
                .flatten()
            else {
                cells.push(cell.clone());
                continue;
            };
            if contains_rect(rect, cell_rect) {
                continue;
            }
            cells.push(cell.clone());
        }
        grid.row_mut(row_index).ok_or(EditError::InvalidEdit)?.cells = cells;
    }
    Ok(())
}

fn split_cell(
    grid: &mut TableGrid,
    rects: &[Vec<Option<CellRect>>],
    row: usize,
    cell: usize,
) -> Result<(), EditError> {
    let rect = rects
        .get(row)
        .and_then(|row| row.get(cell))
        .copied()
        .flatten()
        .ok_or(EditError::InvalidEdit)?;
    if rect.right - rect.left == 1 && rect.bottom - rect.top == 1 {
        return Err(EditError::InvalidEdit);
    }
    let original = grid
        .rows
        .get(row)
        .and_then(|row| row.cells.get(cell))
        .cloned()
        .ok_or(EditError::InvalidEdit)?;
    let first_width = original
        .col_widths
        .as_ref()
        .and_then(|widths| widths.first().copied())
        .map(|width| vec![width]);
    let split = TableCell {
        row_span: 1,
        col_span: 1,
        col_widths: first_width,
        ..original.clone()
    };
    for (at_row, table_row_arc) in grid
        .rows
        .iter_mut()
        .enumerate()
        .skip(rect.top)
        .take(rect.bottom - rect.top)
    {
        let table_row = Arc::make_mut(table_row_arc);
        table_row.bump_revision();
        let mut cells = Vec::new();
        for (cell_index, table_cell) in table_row.cells.iter().enumerate() {
            let column = rects
                .get(at_row)
                .and_then(|row| row.get(cell_index))
                .copied()
                .flatten()
                .map(|rect| rect.left)
                .ok_or(EditError::InvalidEdit)?;
            let cell = if at_row == row && cell_index == cell {
                split.clone()
            } else {
                table_cell.clone()
            };
            cells.push((column, cell));
        }
        for column in rect.left..rect.right {
            if at_row == row && column == rect.left {
                continue;
            }
            cells.push((
                column,
                TableCell {
                    header: original.header,
                    row_span: 1,
                    col_span: 1,
                    col_widths: None,
                    align: None,
                    paragraphs: vec![Leaf::default()],
                },
            ));
        }
        cells.sort_by_key(|(column, _)| *column);
        table_row.cells = cells.into_iter().map(|(_, cell)| cell).collect();
    }
    Ok(())
}

fn operation_name(operation: TableOperation) -> &'static str {
    match operation {
        TableOperation::InsertRowBefore => "insert_row_before",
        TableOperation::InsertRowAfter => "insert_row_after",
        TableOperation::DeleteRow => "delete_row",
        TableOperation::InsertColumnBefore => "insert_column_before",
        TableOperation::InsertColumnAfter => "insert_column_after",
        TableOperation::DeleteColumn => "delete_column",
        TableOperation::MergeCells => "merge_cells",
        TableOperation::SplitCell => "split_cell",
        TableOperation::DeleteTable => "delete_table",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Block, LineEnding};
    use crate::markdown_writer::{needs_html, write_block};
    use crate::parse::parse_document;

    const FIXTURE: &str = include_str!("../tests/fixtures/complex-html-table.md");

    fn fixture_table() -> &'static str {
        FIXTURE
            .lines()
            .find(|line| line.starts_with("<table"))
            .expect("fixture has a table")
    }

    fn plain_cell(col_span: u32, row_span: u32) -> TableCell {
        TableCell {
            header: false,
            row_span,
            col_span,
            col_widths: None,
            align: None,
            paragraphs: vec![Leaf::default()],
        }
    }

    fn grid(rows: Vec<Vec<TableCell>>) -> TableGrid {
        TableGrid::from_rows(rows.into_iter().map(TableRow::new).collect(), Vec::new())
    }

    fn document_with(grid: TableGrid) -> SourceDocument {
        SourceDocument::new(
            String::new(),
            vec![Block::new(BlockContent::Table(grid), String::new())],
            String::new(),
            LineEnding::Lf,
        )
    }

    fn table_block(document: &SourceDocument) -> usize {
        document
            .blocks
            .iter()
            .position(|block| matches!(block.content(), BlockContent::Table(_)))
            .expect("document has a table")
    }

    fn grid_of(document: &SourceDocument) -> &TableGrid {
        let BlockContent::Table(grid) = document.blocks[table_block(document)].content() else {
            panic!("expected table");
        };
        grid
    }

    fn caret(document: &SourceDocument, leaf: u32, offset: usize) -> Selection {
        Selection::caret(Position {
            block: document.blocks[table_block(document)].id,
            leaf,
            offset,
        })
    }

    fn apply_plan(
        document: &mut SourceDocument,
        selection: Selection,
        operation: TableOperation,
    ) -> Transaction {
        let transaction =
            plan_table_operation(document, &selection, operation).expect("operation plans");
        crate::editing::apply(document, &transaction, true).expect("operation applies");
        transaction
    }

    #[test]
    fn legacy_table_parses_spans_headers_and_paragraphs() {
        let grid = parse_table_html(fixture_table()).expect("fixture table parses");
        let map = table_map(&grid).expect("map builds");
        assert_eq!((map.width, map.height), (3, 4));
        assert_eq!(map.slots[0], (0, 0));
        assert_eq!(map.slots[1], (0, 1));
        assert_eq!(map.slots[2], (0, 1));
        assert_eq!(map.slots[3], (1, 0));
        assert_eq!(map.slots[2 * 3], (1, 0));
        assert!(grid.rows[0].cells[0].header);
        assert_eq!(grid.rows[0].cells[1].col_span, 2);
        assert_eq!(grid.rows[1].cells[0].row_span, 2);
        assert_eq!(grid.rows[1].cells[1].paragraphs.len(), 2);
        assert_eq!(grid.rows[1].cells[1].paragraphs[1].text, "人物入画");
        assert_eq!(grid.rows[2].cells[1].paragraphs[0].marks.len(), 1);
        assert_eq!(
            grid.rows[2].cells[1].paragraphs[0].marks[0].mark,
            crate::document::Mark::Underline
        );
        assert!(grid.rows[3].cells[0].header);
        assert_eq!(grid.rows[3].cells[1].col_span, 2);
    }

    #[test]
    fn table_map_rejects_overlaps() {
        let overlapping = grid(vec![
            vec![plain_cell(1, 2), plain_cell(1, 1), plain_cell(1, 2)],
            vec![plain_cell(2, 1)],
        ]);
        assert_eq!(table_map(&overlapping), Err(EditError::InvalidEdit));
        let short_row = grid(vec![
            vec![plain_cell(1, 1), plain_cell(1, 1)],
            vec![plain_cell(1, 1)],
        ]);
        assert_eq!(table_map(&short_row), Err(EditError::InvalidEdit));
        let valid = grid(vec![
            vec![plain_cell(1, 2), plain_cell(1, 1)],
            vec![plain_cell(1, 1)],
        ]);
        let map = table_map(&valid).expect("map builds");
        assert_eq!((map.width, map.height), (2, 2));
        assert_eq!(map.slots, vec![(0, 0), (0, 1), (0, 0), (1, 0)]);
    }

    #[test]
    fn nested_or_unknown_table_markup_is_rejected() {
        assert!(parse_table_html(
            "<table><tbody><tr><td><table><tbody><tr><td>x</td></tr></tbody></table></td></tr></tbody></table>"
        )
        .is_err());
        assert!(
            parse_table_html("<table class=\"x\"><tbody><tr><td>x</td></tr></tbody></table>")
                .is_err()
        );
        assert!(
            parse_table_html("<table><tbody><tr><td colspan=\"0\">x</td></tr></tbody></table>")
                .is_err()
        );
        assert!(
            parse_table_html("<table><tbody><tr><td><div>x</div></td></tr></tbody></table>")
                .is_err()
        );
        assert!(
            parse_table_html(
                "<table><tbody><tr><td style=\"color: red\">x</td></tr></tbody></table>"
            )
            .is_err()
        );
        assert!(
            parse_table_html("<table><tbody><tr><td rowspan=\"2\">x</td></tr></tbody></table>")
                .is_err()
        );
        let inline = parse_table_html(
            "<table><tbody><tr><td>plain <strong>bold</strong></td></tr></tbody></table>",
        )
        .expect("inline cell parses");
        assert_eq!(inline.rows[0].cells[0].paragraphs.len(), 1);
        assert_eq!(inline.rows[0].cells[0].paragraphs[0].text, "plain bold");
    }

    #[test]
    fn insert_and_delete_rows_and_columns_respect_spans() {
        let mut document = document_with(parse_table_html(fixture_table()).expect("parses"));
        let leaf = cell_first_leaf(grid_of(&document), 2, 0);
        let selection = caret(&document, leaf, 0);
        let transaction = apply_plan(&mut document, selection, TableOperation::InsertRowBefore);
        assert_eq!(grid_of(&document).rows.len(), 5);
        assert_eq!(grid_of(&document).rows[1].cells[0].row_span, 3);
        assert_eq!(grid_of(&document).rows[2].cells.len(), 2);
        assert_eq!(grid_of(&document).rows[2].cells[0].paragraphs[0].text, "");
        assert_eq!(
            grid_of(&document).rows[3].cells[0].paragraphs[0].text,
            "近景"
        );
        let selection = transaction.selection_after;
        apply_plan(&mut document, selection, TableOperation::DeleteRow);
        assert_eq!(grid_of(&document).rows.len(), 4);
        assert_eq!(grid_of(&document).rows[1].cells[0].row_span, 2);
        assert_eq!(
            grid_of(&document).rows[2].cells[0].paragraphs[0].text,
            "近景"
        );
        let before = table_map(grid_of(&document)).expect("map builds");
        let leaf = cell_first_leaf(grid_of(&document), 2, 0);
        let selection = caret(&document, leaf, 0);
        let transaction = apply_plan(&mut document, selection, TableOperation::InsertColumnAfter);
        assert_eq!(table_map(grid_of(&document)).expect("map builds").width, 4);
        assert_eq!(grid_of(&document).rows[0].cells[1].col_span, 3);
        assert_eq!(
            cell_of_leaf(grid_of(&document), transaction.selection_after.head.leaf),
            Some((2, 0))
        );
        let inserted = caret(&document, cell_first_leaf(grid_of(&document), 1, 2), 0);
        apply_plan(&mut document, inserted, TableOperation::DeleteColumn);
        assert_eq!(grid_of(&document).rows.len(), 4);
        assert_eq!(grid_of(&document).rows[0].cells[1].col_span, 2);
        assert_eq!(table_map(grid_of(&document)).expect("map builds"), before);
    }

    #[test]
    fn merge_and_split_cells() {
        let mut document = document_with(grid(vec![
            vec![plain_cell(1, 1), plain_cell(1, 1)],
            vec![plain_cell(1, 1), plain_cell(1, 1)],
        ]));
        let selection = Selection {
            anchor: caret(&document, 0, 0).anchor,
            head: caret(&document, 3, 0).anchor,
        };
        apply_plan(&mut document, selection, TableOperation::MergeCells);
        let merged = &grid_of(&document).rows[0].cells[0];
        assert_eq!((merged.row_span, merged.col_span), (2, 2));
        assert!(grid_of(&document).rows[1].cells.is_empty());
        let selection = caret(&document, 0, 0);
        apply_plan(&mut document, selection, TableOperation::SplitCell);
        let split = grid_of(&document);
        assert_eq!(split.rows[0].cells.len(), 2);
        assert_eq!(split.rows[1].cells.len(), 2);
        assert_eq!(split.rows[0].cells[0].row_span, 1);
        assert_eq!(split.rows[0].cells[0].col_span, 1);
        assert!(
            split.rows[1]
                .cells
                .iter()
                .all(|cell| cell.paragraphs.iter().all(|leaf| leaf.is_empty()))
        );
    }

    #[test]
    fn merge_rejects_partial_span_cover() {
        let document = document_with(grid(vec![
            vec![plain_cell(1, 1), plain_cell(2, 1)],
            vec![plain_cell(1, 1), plain_cell(1, 1), plain_cell(1, 1)],
        ]));
        let selection = Selection {
            anchor: caret(&document, 0, 0).anchor,
            head: caret(&document, 3, 0).anchor,
        };
        let selected = cell_selection(&document, &selection).expect("cells selected");
        assert_eq!(selected.1, vec![0, 1, 2, 3, 4]);
        assert!(matches!(
            plan_table_operation(&document, &selection, TableOperation::MergeCells),
            Err(EditError::InvalidEdit)
        ));
    }

    #[test]
    fn gfm_table_stays_compact_until_merge() {
        let mut document =
            parse_document("| a | b |\n| --- | --- |\n| c | d |\n").expect("document parses");
        let last_row = grid_of(&document).rows.len() - 1;
        let leaf = cell_first_leaf(grid_of(&document), last_row, 0);
        let selection = caret(&document, leaf, 0);
        apply_plan(&mut document, selection, TableOperation::InsertRowAfter);
        let index = table_block(&document);
        let content = document.blocks[index].content();
        assert!(!needs_html(content));
        let written = write_block(content, LineEnding::Lf).expect("table writes");
        assert!(written.contains('|'));
        assert!(!written.contains("<table"));
        let selection = Selection {
            anchor: caret(&document, 0, 0).anchor,
            head: caret(&document, 1, 0).anchor,
        };
        apply_plan(&mut document, selection, TableOperation::MergeCells);
        let content = document.blocks[index].content();
        assert!(needs_html(content));
        let written = write_block(content, LineEnding::Lf).expect("table writes");
        assert!(written.starts_with("<table"));
    }

    #[test]
    fn written_table_reparses_to_same_grid() {
        let grid = parse_table_html(fixture_table()).expect("fixture table parses");
        let written = write_table_html(&grid).expect("table writes");
        let reparsed = parse_table_html(&written).expect("written table parses");
        assert_eq!(reparsed, grid);
        assert_eq!(
            table_map(&reparsed).expect("map builds"),
            table_map(&grid).expect("map builds")
        );
    }

    #[test]
    fn collapsed_selection_is_not_a_cell_selection() {
        let document = document_with(grid(vec![
            vec![plain_cell(1, 1), plain_cell(1, 1)],
            vec![plain_cell(1, 1), plain_cell(1, 1)],
        ]));
        let collapsed = caret(&document, 3, 0);
        assert!(collapsed.is_collapsed());
        assert_eq!(cell_selection(&document, &collapsed), None);
        let range = Selection {
            anchor: caret(&document, 0, 0).anchor,
            head: caret(&document, 3, 0).anchor,
        };
        assert!(cell_selection(&document, &range).is_some());
    }

    fn naive_cell_selection(
        document: &SourceDocument,
        selection: &Selection,
    ) -> Option<(BlockId, Vec<u32>)> {
        if selection.is_collapsed() || selection.anchor.block != selection.head.block {
            return None;
        }
        let block = document.block(selection.anchor.block)?;
        let BlockContent::Table(grid) = block.content() else {
            return None;
        };
        let map = table_map(grid).ok()?;
        let rects = cell_rects(grid, &map);
        let first = cell_of_leaf(grid, selection.anchor.leaf)?;
        let second = cell_of_leaf(grid, selection.head.leaf)?;
        if first == second {
            return None;
        }
        let first_rect = *rects.get(first.0)?.get(first.1)?.as_ref()?;
        let second_rect = *rects.get(second.0)?.get(second.1)?.as_ref()?;
        let mut rect = CellRect {
            top: first_rect.top.min(second_rect.top),
            left: first_rect.left.min(second_rect.left),
            bottom: first_rect.bottom.max(second_rect.bottom),
            right: first_rect.right.max(second_rect.right),
        };
        loop {
            let mut grown = rect;
            for row in &rects {
                for candidate in row.iter().flatten() {
                    if candidate.top < rect.bottom
                        && candidate.bottom > rect.top
                        && candidate.left < rect.right
                        && candidate.right > rect.left
                    {
                        grown.top = grown.top.min(candidate.top);
                        grown.left = grown.left.min(candidate.left);
                        grown.bottom = grown.bottom.max(candidate.bottom);
                        grown.right = grown.right.max(candidate.right);
                    }
                }
            }
            if grown == rect {
                break;
            }
            rect = grown;
        }
        let mut leaves = Vec::new();
        for (row_index, row) in grid.rows.iter().enumerate() {
            for (cell_index, _) in row.cells.iter().enumerate() {
                if let Some(candidate) = rects
                    .get(row_index)
                    .and_then(|r| r.get(cell_index))
                    .and_then(|r| r.as_ref())
                    && candidate.top >= rect.top
                    && candidate.bottom <= rect.bottom
                    && candidate.left >= rect.left
                    && candidate.right <= rect.right
                {
                    let start = cell_first_leaf(grid, row_index, cell_index);
                    let count = row.cells[cell_index].paragraphs.len() as u32;
                    leaves.extend(start..start + count);
                }
            }
        }
        Some((block.id, leaves))
    }

    #[test]
    fn cell_selection_matches_naive_reference_on_merged_and_reverse_drags() {
        let chained_grid = grid(vec![
            vec![plain_cell(2, 1), plain_cell(1, 2), plain_cell(1, 1)],
            vec![plain_cell(1, 1), plain_cell(2, 2)],
            vec![plain_cell(1, 2)],
            vec![plain_cell(1, 1), plain_cell(1, 2), plain_cell(1, 1)],
        ]);
        let fixture_grid = parse_table_html(fixture_table()).expect("fixture table parses");
        for table_grid in [chained_grid, fixture_grid] {
            let document = document_with(table_grid);
            let block_id = document.blocks[0].id;
            let leaf_count = document.blocks[0].content().leaf_count();
            for anchor_leaf in 0..leaf_count {
                for head_leaf in 0..leaf_count {
                    let selection = Selection {
                        anchor: Position {
                            block: block_id,
                            leaf: anchor_leaf as u32,
                            offset: 0,
                        },
                        head: Position {
                            block: block_id,
                            leaf: head_leaf as u32,
                            offset: usize::from(anchor_leaf == head_leaf),
                        },
                    };
                    assert_eq!(
                        cell_selection(&document, &selection),
                        naive_cell_selection(&document, &selection),
                        "mismatch for anchor={anchor_leaf} head={head_leaf}"
                    );
                }
            }
        }
    }

    #[test]
    fn excessive_colspan_is_rejected_without_allocating() {
        let html_table = "<table><tr><td colspan=\"4294967295\">x</td></tr></table>";
        assert!(parse_table_html(html_table).is_err());

        let huge_grid = grid(vec![vec![plain_cell(MAX_TABLE_SPAN + 1, 1)]]);
        assert_eq!(
            build_table_layout_index(&huge_grid).unwrap_err(),
            EditError::InvalidEdit
        );

        let wide_row: Vec<TableCell> = (0..=MAX_TABLE_COLUMNS).map(|_| plain_cell(1, 1)).collect();
        let wide_grid = grid(vec![wide_row]);
        assert_eq!(
            build_table_layout_index(&wide_grid).unwrap_err(),
            EditError::InvalidEdit
        );
    }
}
