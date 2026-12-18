use std::cmp::Ordering;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

use crate::contracts::EditError;
use crate::document::{
    Align, Block, BlockContent, BlockId, Leaf, List, ListItem, Mark, OBJECT_REPLACEMENT, Position,
    Selection, SourceDocument, TableGrid, TableRow,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Backward,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Granularity {
    Grapheme,
    Word,
    Leaf,
    Document,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockType {
    Paragraph,
    Heading(u8),
    CodeBlock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListType {
    Bullet,
    Ordered,
    Task,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EditOperation {
    InsertText(String),
    Delete(Direction, Granularity),
    SplitBlock,
    InsertHardBreak,
    ToggleMark(Mark),
    SetBlockType(BlockType),
    ToggleQuote,
    ToggleList(ListType),
    SetAlign(Option<Align>),
    ToggleTask {
        block: BlockId,
        leaf: u32,
    },
    InsertFragment(Vec<BlockContent>),
    ReplaceRange {
        block: BlockId,
        leaf: u32,
        range: std::ops::Range<usize>,
        text: String,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct BlockSplice {
    pub(crate) at: usize,
    pub(crate) removed: Vec<Block>,
    pub(crate) inserted: Vec<Block>,
}

#[derive(Clone, Debug)]
pub(crate) struct Transaction {
    pub(crate) at: usize,
    pub(crate) removed: Vec<Block>,
    pub(crate) inserted: Vec<Block>,
    pub(crate) extra_splices: Vec<BlockSplice>,
    pub(crate) selection_before: Selection,
    pub(crate) selection_after: Selection,
}

pub(crate) fn plan(
    document: &SourceDocument,
    selection: &Selection,
    stored_marks: Option<&[Mark]>,
    operation: EditOperation,
) -> Result<Transaction, EditError> {
    if !position_valid(document, selection.anchor) || !position_valid(document, selection.head) {
        return Err(EditError::InvalidEdit);
    }
    let (start, end) = document.ordered(selection).ok_or(EditError::InvalidEdit)?;
    if let Some(result) =
        try_plan_single_block(document, selection, start, end, stored_marks, &operation)
    {
        return result;
    }
    let mut blocks = document.blocks.clone();
    let double = document.line_ending.double().to_string();
    let mut caret = start;
    let delete_first = !selection.is_collapsed()
        && matches!(
            operation,
            EditOperation::InsertText(_)
                | EditOperation::SplitBlock
                | EditOperation::InsertHardBreak
                | EditOperation::InsertFragment(_)
        );
    if delete_first {
        caret = delete_range(document, &mut blocks, start, end)?;
    }
    let keep_selection = matches!(
        operation,
        EditOperation::ToggleMark(_) | EditOperation::SetAlign(_)
    );
    match operation {
        EditOperation::InsertText(text) => {
            caret = insert_text(&mut blocks, caret, stored_marks, &text, &double)?;
        }
        EditOperation::Delete(direction, granularity) => {
            if !selection.is_collapsed() {
                caret = delete_range(document, &mut blocks, start, end)?;
            } else {
                let leaf = leaf_at(&blocks, caret).ok_or(EditError::InvalidEdit)?;
                let at_start = caret.offset == 0;
                let at_end = caret.offset == leaf.len();
                if direction == Direction::Backward && at_start {
                    caret = delete_backward_at_start(document, &mut blocks, caret, &double)?;
                } else if direction == Direction::Forward && at_end {
                    caret = delete_forward_at_end(document, &mut blocks, caret)?;
                } else {
                    let moved = move_position(document, caret, direction, granularity);
                    match document.compare(caret, moved) {
                        Some(Ordering::Greater) => {
                            caret = delete_range(document, &mut blocks, moved, caret)?;
                        }
                        Some(Ordering::Less) => {
                            caret = delete_range(document, &mut blocks, caret, moved)?;
                        }
                        Some(Ordering::Equal) | None => {}
                    }
                }
            }
        }
        EditOperation::SplitBlock => {
            caret = split_block_at(&mut blocks, caret, &double)?;
        }
        EditOperation::InsertHardBreak => {
            let leaf = leaf_mut_at(&mut blocks, caret).ok_or(EditError::InvalidEdit)?;
            leaf.splice(
                caret.offset..caret.offset,
                Leaf {
                    text: "\n".to_string(),
                    ..Leaf::default()
                },
            )?;
            caret.offset += 1;
        }
        EditOperation::ToggleMark(mark) => {
            if matches!(mark, Mark::Link { .. }) || selection.is_collapsed() {
                return Err(EditError::InvalidEdit);
            }
            let ranges = selection_ranges(document, selection);
            if ranges.is_empty() {
                return Err(EditError::InvalidEdit);
            }
            let enabled = !ranges
                .iter()
                .all(|(block, leaf, range)| mark_covers(document, *block, *leaf, range, &mark));
            for (block, leaf, range) in &ranges {
                let Some(content) = content_mut(&mut blocks, *block) else {
                    return Err(EditError::InvalidEdit);
                };
                let target = content.leaf_mut(*leaf).ok_or(EditError::InvalidEdit)?;
                target.set_mark(range.clone(), mark.clone(), enabled)?;
            }
        }
        EditOperation::SetBlockType(block_type) => {
            let index = blocks
                .iter()
                .position(|block| block.id == caret.block)
                .ok_or(EditError::InvalidEdit)?;
            let converted = match (blocks[index].content(), block_type) {
                (BlockContent::Paragraph(leaf), BlockType::Paragraph) => {
                    BlockContent::Paragraph(leaf.clone())
                }
                (BlockContent::Paragraph(leaf), BlockType::Heading(level)) => {
                    BlockContent::Heading {
                        level: level.clamp(1, 6),
                        text: leaf.clone(),
                    }
                }
                (BlockContent::Paragraph(leaf), BlockType::CodeBlock) => BlockContent::CodeBlock {
                    fence: None,
                    info: String::new(),
                    text: Leaf::plain(&leaf.text),
                },
                (BlockContent::Heading { text, .. }, BlockType::Paragraph) => {
                    BlockContent::Paragraph(text.clone())
                }
                (BlockContent::Heading { text, .. }, BlockType::Heading(target)) => {
                    BlockContent::Heading {
                        level: target.clamp(1, 6),
                        text: text.clone(),
                    }
                }
                (BlockContent::Heading { text, .. }, BlockType::CodeBlock) => {
                    BlockContent::CodeBlock {
                        fence: None,
                        info: String::new(),
                        text: Leaf::plain(&text.text),
                    }
                }
                (BlockContent::CodeBlock { text, .. }, BlockType::Paragraph) => {
                    BlockContent::Paragraph(text.clone())
                }
                (BlockContent::CodeBlock { text, .. }, BlockType::Heading(level)) => {
                    BlockContent::Heading {
                        level: level.clamp(1, 6),
                        text: text.clone(),
                    }
                }
                (content @ BlockContent::CodeBlock { .. }, BlockType::CodeBlock) => content.clone(),
                (_, _) => return Err(EditError::InvalidEdit),
            };
            blocks[index] = blocks[index].with_content(converted);
            caret.offset = caret
                .offset
                .min(leaf_at(&blocks, caret).map(|leaf| leaf.len()).unwrap_or(0));
        }
        EditOperation::ToggleQuote => {
            let first = document
                .index_of(start.block)
                .ok_or(EditError::InvalidEdit)?;
            let last = document.index_of(end.block).ok_or(EditError::InvalidEdit)?;
            caret = toggle_quote(&mut blocks, first, last, &double)?;
        }
        EditOperation::ToggleList(list_type) => {
            let first = document
                .index_of(start.block)
                .ok_or(EditError::InvalidEdit)?;
            let last = document.index_of(end.block).ok_or(EditError::InvalidEdit)?;
            caret = toggle_list(&mut blocks, first, last, list_type, &double)?;
        }
        EditOperation::SetAlign(align) => {
            let align = match align {
                Some(Align::Left) => None,
                value => value,
            };
            let ranges = selection_ranges(document, selection);
            if ranges.is_empty() {
                let leaf = leaf_mut_at(&mut blocks, caret).ok_or(EditError::InvalidEdit)?;
                leaf.align = align;
            } else {
                for (block, leaf, _) in ranges {
                    let Some(content) = content_mut(&mut blocks, block) else {
                        return Err(EditError::InvalidEdit);
                    };
                    let target = content.leaf_mut(leaf).ok_or(EditError::InvalidEdit)?;
                    target.align = align;
                }
            }
        }
        EditOperation::ToggleTask { block, leaf } => {
            let Some(content) = content_mut(&mut blocks, block) else {
                return Err(EditError::InvalidEdit);
            };
            let BlockContent::List(list) = content else {
                return Err(EditError::InvalidEdit);
            };
            let mut base = 0u32;
            let mut found = false;
            for item in &mut list.items {
                let count = item
                    .children
                    .iter()
                    .map(|child| child.leaves().len() as u32)
                    .sum::<u32>();
                if leaf >= base && leaf < base + count {
                    let Some(checked) = item.checked else {
                        return Err(EditError::InvalidEdit);
                    };
                    item.checked = Some(!checked);
                    found = true;
                    break;
                }
                base += count;
            }
            if !found {
                return Err(EditError::InvalidEdit);
            }
            caret = Position {
                block,
                leaf,
                offset: 0,
            };
        }
        EditOperation::InsertFragment(fragments) => {
            caret = insert_fragment(&mut blocks, caret, fragments, &double)?;
        }
        EditOperation::ReplaceRange {
            block,
            leaf,
            range,
            text,
        } => {
            let content = content_mut(&mut blocks, block).ok_or(EditError::InvalidEdit)?;
            let target = content.leaf_mut(leaf).ok_or(EditError::InvalidEdit)?;
            if range.start > range.end
                || range.end > target.len()
                || !target.text.is_char_boundary(range.start)
                || !target.text.is_char_boundary(range.end)
            {
                return Err(EditError::InvalidEdit);
            }
            let marks = target.marks_at(range.start);
            let text: String = text
                .chars()
                .filter(|character| *character != OBJECT_REPLACEMENT)
                .collect();
            let inserted = leaf_with_marks(&text, &marks);
            target.splice(range.clone(), inserted)?;
            caret = Position {
                block,
                leaf,
                offset: range.start + text.len(),
            };
        }
    }
    let selection_after = if keep_selection {
        *selection
    } else {
        Selection::caret(caret)
    };
    build_transaction(document, blocks, *selection, selection_after)
}

fn apply_single_splice(
    document: &mut SourceDocument,
    at: usize,
    removed: &[Block],
    inserted: &[Block],
    forward: bool,
) -> Result<(), EditError> {
    let (expected, replacement) = if forward {
        (removed, inserted)
    } else {
        (inserted, removed)
    };
    if at > document.blocks.len() || at + expected.len() > document.blocks.len() {
        return Err(EditError::InvalidEdit);
    }
    for (index, expected_block) in expected.iter().enumerate() {
        let Some(actual) = document.blocks.get(at + index) else {
            return Err(EditError::InvalidEdit);
        };
        if actual.id != expected_block.id {
            return Err(EditError::InvalidEdit);
        }
    }
    document.splice_blocks(at, expected.len(), replacement.to_vec())?;
    Ok(())
}

pub(crate) fn apply(
    document: &mut SourceDocument,
    transaction: &Transaction,
    forward: bool,
) -> Result<(), EditError> {
    if transaction.extra_splices.is_empty() {
        return apply_single_splice(
            document,
            transaction.at,
            &transaction.removed,
            &transaction.inserted,
            forward,
        );
    }
    if forward {
        for splice in transaction.extra_splices.iter().rev() {
            apply_single_splice(document, splice.at, &splice.removed, &splice.inserted, true)?;
        }
        apply_single_splice(
            document,
            transaction.at,
            &transaction.removed,
            &transaction.inserted,
            true,
        )?;
    } else {
        apply_single_splice(
            document,
            transaction.at,
            &transaction.removed,
            &transaction.inserted,
            false,
        )?;
        for splice in &transaction.extra_splices {
            apply_single_splice(
                document,
                splice.at,
                &splice.removed,
                &splice.inserted,
                false,
            )?;
        }
    }
    Ok(())
}

fn finish_single_block_transaction(
    document: &SourceDocument,
    block_index: usize,
    edited: Block,
    selection_before: Selection,
    selection_after: Selection,
) -> Result<Transaction, EditError> {
    let original = document
        .blocks
        .get(block_index)
        .ok_or(EditError::InvalidEdit)?;
    let single = [edited];
    let selection_after = clamp_selection(&single, selection_after)
        .or_else(|| {
            single.first().map(|block| {
                Selection::caret(Position {
                    block: block.id,
                    leaf: 0,
                    offset: 0,
                })
            })
        })
        .unwrap_or(selection_after);
    if same_block(original, &single[0]) {
        return Ok(Transaction {
            at: block_index,
            removed: Vec::new(),
            inserted: Vec::new(),
            extra_splices: Vec::new(),
            selection_before,
            selection_after,
        });
    }
    Ok(Transaction {
        at: block_index,
        removed: vec![original.clone()],
        inserted: single.to_vec(),
        extra_splices: Vec::new(),
        selection_before,
        selection_after,
    })
}

fn try_plan_single_block(
    document: &SourceDocument,
    selection: &Selection,
    start: Position,
    end: Position,
    stored_marks: Option<&[Mark]>,
    operation: &EditOperation,
) -> Option<Result<Transaction, EditError>> {
    let double = document.line_ending.double();
    match operation {
        EditOperation::InsertText(text) => {
            if start.block != end.block || start.leaf != end.leaf {
                return None;
            }
            let block_index = document.index_of(start.block)?;
            let original = document.blocks.get(block_index)?;
            let in_code = matches!(original.content(), BlockContent::CodeBlock { .. });
            if !in_code && text.contains('\n') {
                return None;
            }
            Some((|| {
                let mut single = vec![original.clone()];
                let mut caret = start;
                if !selection.is_collapsed() {
                    let target = single[0]
                        .content_mut()
                        .leaf_mut(start.leaf)
                        .ok_or(EditError::InvalidEdit)?;
                    target.splice(start.offset..end.offset, Leaf::default())?;
                }
                caret = insert_text(&mut single, caret, stored_marks, text, double)?;
                let edited = single.into_iter().next().ok_or(EditError::InvalidEdit)?;
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    Selection::caret(caret),
                )
            })())
        }
        EditOperation::Delete(direction, granularity) => {
            let (del_start, del_end) = if !selection.is_collapsed() {
                if start.block != end.block || start.leaf != end.leaf {
                    return None;
                }
                (start, end)
            } else {
                let leaf = document.leaf(start)?;
                let at_start = start.offset == 0;
                let at_end = start.offset == leaf.len();
                if (*direction == Direction::Backward && at_start)
                    || (*direction == Direction::Forward && at_end)
                {
                    return None;
                }
                let moved = move_position(document, start, *direction, *granularity);
                if moved.block != start.block || moved.leaf != start.leaf {
                    return None;
                }
                match document.compare(start, moved) {
                    Some(Ordering::Greater) => (moved, start),
                    Some(Ordering::Less) => (start, moved),
                    Some(Ordering::Equal) | None => (start, start),
                }
            };
            let block_index = document.index_of(del_start.block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                let mut edited = original.clone();
                if del_start.offset < del_end.offset {
                    let target = edited
                        .content_mut()
                        .leaf_mut(del_start.leaf)
                        .ok_or(EditError::InvalidEdit)?;
                    target.splice(del_start.offset..del_end.offset, Leaf::default())?;
                }
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    Selection::caret(del_start),
                )
            })())
        }
        EditOperation::InsertHardBreak => {
            if start.block != end.block || start.leaf != end.leaf {
                return None;
            }
            let block_index = document.index_of(start.block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                let mut edited = original.clone();
                let target = edited
                    .content_mut()
                    .leaf_mut(start.leaf)
                    .ok_or(EditError::InvalidEdit)?;
                if !selection.is_collapsed() {
                    target.splice(start.offset..end.offset, Leaf::default())?;
                }
                target.splice(
                    start.offset..start.offset,
                    Leaf {
                        text: "\n".to_string(),
                        ..Leaf::default()
                    },
                )?;
                let caret = Position {
                    offset: start.offset + 1,
                    ..start
                };
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    Selection::caret(caret),
                )
            })())
        }
        EditOperation::ReplaceRange {
            block,
            leaf,
            range,
            text,
        } => {
            let block_index = document.index_of(*block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                let mut edited = original.clone();
                let target = edited
                    .content_mut()
                    .leaf_mut(*leaf)
                    .ok_or(EditError::InvalidEdit)?;
                if range.start > range.end
                    || range.end > target.len()
                    || !target.text.is_char_boundary(range.start)
                    || !target.text.is_char_boundary(range.end)
                {
                    return Err(EditError::InvalidEdit);
                }
                let marks = target.marks_at(range.start);
                let filtered: String = text
                    .chars()
                    .filter(|character| *character != OBJECT_REPLACEMENT)
                    .collect();
                let inserted = leaf_with_marks(&filtered, &marks);
                target.splice(range.clone(), inserted)?;
                let caret = Position {
                    block: *block,
                    leaf: *leaf,
                    offset: range.start + filtered.len(),
                };
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    Selection::caret(caret),
                )
            })())
        }
        EditOperation::ToggleMark(mark) => {
            if start.block != end.block {
                return None;
            }
            let block_index = document.index_of(start.block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                if matches!(mark, Mark::Link { .. }) || selection.is_collapsed() {
                    return Err(EditError::InvalidEdit);
                }
                let ranges = selection_ranges(document, selection);
                if ranges.is_empty() {
                    return Err(EditError::InvalidEdit);
                }
                let enabled = !ranges
                    .iter()
                    .all(|(block, leaf, range)| mark_covers(document, *block, *leaf, range, mark));
                let mut edited = original.clone();
                let content = edited.content_mut();
                for (_, leaf, range) in &ranges {
                    let target = content.leaf_mut(*leaf).ok_or(EditError::InvalidEdit)?;
                    target.set_mark(range.clone(), mark.clone(), enabled)?;
                }
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    *selection,
                )
            })())
        }
        EditOperation::SetAlign(align) => {
            if start.block != end.block {
                return None;
            }
            let block_index = document.index_of(start.block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                let effective = match align {
                    Some(Align::Left) => None,
                    value => *value,
                };
                let ranges = selection_ranges(document, selection);
                let mut edited = original.clone();
                if ranges.is_empty() {
                    let target = edited
                        .content_mut()
                        .leaf_mut(start.leaf)
                        .ok_or(EditError::InvalidEdit)?;
                    target.align = effective;
                } else {
                    let content = edited.content_mut();
                    for (_, leaf, _) in ranges {
                        let target = content.leaf_mut(leaf).ok_or(EditError::InvalidEdit)?;
                        target.align = effective;
                    }
                }
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    *selection,
                )
            })())
        }
        EditOperation::ToggleTask { block, leaf } => {
            let block_index = document.index_of(*block)?;
            let original = document.blocks.get(block_index)?;
            Some((|| {
                let mut edited = original.clone();
                let BlockContent::List(list) = edited.content_mut() else {
                    return Err(EditError::InvalidEdit);
                };
                let mut base = 0u32;
                let mut found = false;
                for item in &mut list.items {
                    let count = item
                        .children
                        .iter()
                        .map(|child| child.leaves().len() as u32)
                        .sum::<u32>();
                    if *leaf >= base && *leaf < base + count {
                        let Some(checked) = item.checked else {
                            return Err(EditError::InvalidEdit);
                        };
                        item.checked = Some(!checked);
                        found = true;
                        break;
                    }
                    base += count;
                }
                if !found {
                    return Err(EditError::InvalidEdit);
                }
                let caret = Position {
                    block: *block,
                    leaf: *leaf,
                    offset: 0,
                };
                finish_single_block_transaction(
                    document,
                    block_index,
                    edited,
                    *selection,
                    Selection::caret(caret),
                )
            })())
        }
        _ => None,
    }
}

pub(crate) fn move_position(
    document: &SourceDocument,
    position: Position,
    direction: Direction,
    granularity: Granularity,
) -> Position {
    match granularity {
        Granularity::Document => match direction {
            Direction::Backward => document.first_position().unwrap_or(position),
            Direction::Forward => document.last_position().unwrap_or(position),
        },
        Granularity::Leaf => match document.leaf(position) {
            Some(leaf) => Position {
                offset: match direction {
                    Direction::Backward => 0,
                    Direction::Forward => leaf.len(),
                },
                ..position
            },
            None => position,
        },
        Granularity::Grapheme => move_by(
            document,
            position,
            direction,
            |text, offset, direction| match direction {
                Direction::Backward => text[..offset]
                    .grapheme_indices(true)
                    .next_back()
                    .map(|(index, _)| index),
                Direction::Forward => text[offset..]
                    .graphemes(true)
                    .next()
                    .map(|grapheme| offset + grapheme.len()),
            },
        ),
        Granularity::Word => move_by(document, position, direction, |text, offset, direction| {
            move_word(text, offset, direction)
        }),
    }
}

fn move_by(
    document: &SourceDocument,
    position: Position,
    direction: Direction,
    step: impl Fn(&str, usize, Direction) -> Option<usize>,
) -> Position {
    let Some(leaf) = document.leaf(position) else {
        return position;
    };
    let clamped = clamp_char_boundary(&leaf.text, position.offset);
    if let Some(offset) = step(&leaf.text, clamped, direction) {
        return Position { offset, ..position };
    }
    match direction {
        Direction::Backward => previous_leaf_end(document, position).unwrap_or(position),
        Direction::Forward => next_leaf_start(document, position).unwrap_or(position),
    }
}

fn move_word(text: &str, offset: usize, direction: Direction) -> Option<usize> {
    let offset = clamp_char_boundary(text, offset);
    match direction {
        Direction::Forward => {
            let mut position = offset;
            let mut seen_word = false;
            for (index, segment) in text[offset..].split_word_bound_indices() {
                let end = offset + index + segment.len();
                if segment.trim().is_empty() {
                    position = end;
                    continue;
                }
                if seen_word {
                    break;
                }
                seen_word = true;
                position = end;
            }
            (position > offset).then_some(position)
        }
        Direction::Backward => {
            let mut position = offset;
            let mut seen_word = false;
            for (index, segment) in text[..offset].split_word_bound_indices().rev() {
                if segment.trim().is_empty() {
                    position = index;
                    continue;
                }
                if seen_word {
                    break;
                }
                seen_word = true;
                position = index;
            }
            (position < offset).then_some(position)
        }
    }
}

fn next_leaf_start(document: &SourceDocument, position: Position) -> Option<Position> {
    let block_index = document.index_of(position.block)?;
    for (offset, block) in document.blocks[block_index..].iter().enumerate() {
        let leaves = block.content.leaves();
        let start = if offset == 0 {
            position.leaf as usize + 1
        } else {
            0
        };
        if start < leaves.len() {
            return Some(Position {
                block: block.id,
                leaf: start as u32,
                offset: 0,
            });
        }
    }
    None
}

fn previous_leaf_end(document: &SourceDocument, position: Position) -> Option<Position> {
    let block_index = document.index_of(position.block)?;
    for (offset, block) in document.blocks[..=block_index].iter().enumerate().rev() {
        let leaves = block.content.leaves();
        let end = if offset == block_index {
            position.leaf.checked_sub(1)
        } else {
            leaves.len().checked_sub(1).map(|leaf| leaf as u32)
        };
        if let Some(end) = end
            && let Some(leaf) = leaves.get(end as usize)
        {
            return Some(Position {
                block: block.id,
                leaf: end,
                offset: leaf.len(),
            });
        }
    }
    None
}

pub(crate) fn word_selection(document: &SourceDocument, position: Position) -> Selection {
    let Some(leaf) = document.leaf(position) else {
        return Selection::caret(position);
    };
    let offset = position.offset.min(leaf.len());
    for (index, segment) in leaf.text.split_word_bound_indices() {
        let start = index;
        let end = index + segment.len();
        if offset >= start && offset <= end {
            return Selection {
                anchor: Position {
                    offset: start,
                    ..position
                },
                head: Position {
                    offset: end,
                    ..position
                },
            };
        }
    }
    Selection::caret(position)
}

pub(crate) fn selection_ranges(
    document: &SourceDocument,
    selection: &Selection,
) -> Vec<(BlockId, u32, std::ops::Range<usize>)> {
    let Some((start, end)) = document.ordered(selection) else {
        return Vec::new();
    };
    if selection.is_collapsed() {
        return Vec::new();
    }
    let Some(first_block) = document.index_of(start.block) else {
        return Vec::new();
    };
    let Some(last_block) = document.index_of(end.block) else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    for (offset, block) in document.blocks[first_block..=last_block].iter().enumerate() {
        let index = first_block + offset;
        let mut leaf_index = 0u32;
        block.content.visit_leaves(&mut |leaf| {
            let before_start = index == first_block && leaf_index < start.leaf;
            let after_end = index == last_block && leaf_index > end.leaf;
            if !before_start && !after_end {
                let is_start = index == first_block && leaf_index == start.leaf;
                let is_end = index == last_block && leaf_index == end.leaf;
                let range = match (is_start, is_end) {
                    (true, true) => start.offset..end.offset,
                    (true, false) => start.offset..leaf.len(),
                    (false, true) => 0..end.offset,
                    (false, false) => 0..leaf.len(),
                };
                if range.start < range.end {
                    ranges.push((block.id, leaf_index, range));
                }
            }
            leaf_index += 1;
        });
    }
    ranges
}

pub(crate) fn selected_text(document: &SourceDocument, selection: &Selection) -> String {
    let mut output = String::new();
    let mut previous_block = None;
    for (block, leaf, range) in selection_ranges(document, selection) {
        let Some(content) = document.block(block).map(|block| block.content()) else {
            continue;
        };
        let leaves = content.leaves();
        let Some(target) = leaves.get(leaf as usize) else {
            continue;
        };
        let Some(text) = target.text.get(range) else {
            continue;
        };
        match previous_block {
            Some(previous) if previous == block => output.push('\n'),
            Some(_) => output.push_str("\n\n"),
            None => {}
        }
        output.extend(
            text.chars()
                .filter(|character| *character != OBJECT_REPLACEMENT),
        );
        previous_block = Some(block);
    }
    output
}

fn position_valid(document: &SourceDocument, position: Position) -> bool {
    match document.leaf(position) {
        Some(leaf) => position.offset <= leaf.len() && leaf.text.is_char_boundary(position.offset),
        None => false,
    }
}

fn leaf_at(blocks: &[Block], position: Position) -> Option<&Leaf> {
    let block = blocks.iter().find(|block| block.id == position.block)?;
    block.content.leaves().get(position.leaf as usize).copied()
}

fn leaf_mut_at(blocks: &mut [Block], position: Position) -> Option<&mut Leaf> {
    let block = blocks.iter_mut().find(|block| block.id == position.block)?;
    block.content_mut().leaf_mut(position.leaf)
}

fn content_mut(blocks: &mut [Block], id: BlockId) -> Option<&mut BlockContent> {
    blocks
        .iter_mut()
        .find(|block| block.id == id)
        .map(|block| block.content_mut())
}

fn delete_range(
    document: &SourceDocument,
    blocks: &mut Vec<Block>,
    start: Position,
    end: Position,
) -> Result<Position, EditError> {
    let start_index = blocks
        .iter()
        .position(|block| block.id == start.block)
        .ok_or(EditError::InvalidEdit)?;
    let end_index = blocks
        .iter()
        .position(|block| block.id == end.block)
        .ok_or(EditError::InvalidEdit)?;
    if start_index != end_index
        && (matches!(blocks[start_index].content(), BlockContent::Table(_))
            || matches!(blocks[end_index].content(), BlockContent::Table(_)))
    {
        return Err(EditError::InvalidEdit);
    }
    if start_index == end_index {
        if matches!(blocks[start_index].content(), BlockContent::Table(_)) && start.leaf != end.leaf
        {
            let selection = Selection {
                anchor: start,
                head: end,
            };
            if let Some((block, leaves)) = crate::table::cell_selection(document, &selection)
                && block == start.block
            {
                for leaf in leaves {
                    if let Some(target) = blocks[start_index].content_mut().leaf_mut(leaf) {
                        target.text.clear();
                        target.marks.clear();
                        target.atoms.clear();
                    }
                }
                return Ok(Position { offset: 0, ..start });
            }
        }
        if start.leaf == end.leaf {
            let target = blocks[start_index]
                .content_mut()
                .leaf_mut(start.leaf)
                .ok_or(EditError::InvalidEdit)?;
            target.splice(start.offset..end.offset, Leaf::default())?;
            return Ok(start);
        }
        let prefix = blocks[start_index]
            .content()
            .leaves()
            .get(start.leaf as usize)
            .and_then(|leaf| leaf.slice(0..start.offset).ok())
            .ok_or(EditError::InvalidEdit)?;
        let suffix = blocks[start_index]
            .content()
            .leaves()
            .get(end.leaf as usize)
            .and_then(|leaf| leaf.slice(end.offset..leaf.len()).ok())
            .ok_or(EditError::InvalidEdit)?;
        let mut merged = prefix;
        merged.splice(merged.text.len()..merged.text.len(), suffix)?;
        remove_leaf_range(blocks[start_index].content_mut(), start.leaf + 1, end.leaf);
        blocks[start_index]
            .content_mut()
            .leaf_mut(start.leaf)
            .ok_or(EditError::InvalidEdit)?
            .clone_from(&merged);
        return Ok(start);
    }
    let prefix = blocks[start_index]
        .content()
        .leaves()
        .get(start.leaf as usize)
        .and_then(|leaf| leaf.slice(0..start.offset).ok())
        .ok_or(EditError::InvalidEdit)?;
    let suffix = blocks[end_index]
        .content()
        .leaves()
        .get(end.leaf as usize)
        .and_then(|leaf| leaf.slice(end.offset..leaf.len()).ok())
        .ok_or(EditError::InvalidEdit)?;
    let mut merged = prefix;
    merged.splice(merged.text.len()..merged.text.len(), suffix)?;
    let last_leaf = blocks[start_index].content.leaves().len().saturating_sub(1) as u32;
    if last_leaf > start.leaf {
        remove_leaf_range(blocks[start_index].content_mut(), start.leaf + 1, last_leaf);
    }
    blocks[start_index]
        .content_mut()
        .leaf_mut(start.leaf)
        .ok_or(EditError::InvalidEdit)?
        .clone_from(&merged);
    let end_leaf_count = blocks[end_index].content.leaves().len() as u32;
    let keep_end_block = if end.leaf + 1 < end_leaf_count {
        let mut cursor = 0u32;
        !remove_leaves_in_range(blocks[end_index].content_mut(), 0, end.leaf, &mut cursor)
    } else {
        false
    };
    if keep_end_block {
        blocks.drain(start_index + 1..end_index);
    } else {
        blocks.drain(start_index + 1..=end_index);
    }
    Ok(start)
}

fn remove_leaf_range(content: &mut BlockContent, from: u32, to: u32) {
    if from > to {
        return;
    }
    let mut cursor = 0u32;
    let removed_all = remove_leaves_in_range(content, from, to, &mut cursor);
    if removed_all {
        *content = BlockContent::Paragraph(Leaf::default());
    }
}

fn remove_leaves_in_range(
    content: &mut BlockContent,
    from: u32,
    to: u32,
    cursor: &mut u32,
) -> bool {
    match content {
        BlockContent::Paragraph(_) => {
            let index = *cursor;
            *cursor += 1;
            (from..=to).contains(&index)
        }
        BlockContent::Heading { text, .. } | BlockContent::CodeBlock { text, .. } => {
            let index = *cursor;
            *cursor += 1;
            if (from..=to).contains(&index) {
                *text = Leaf::default();
            }
            false
        }
        BlockContent::Quote(children) => {
            let mut index = 0;
            while index < children.len() {
                if remove_leaves_in_range(&mut children[index], from, to, cursor) {
                    children.remove(index);
                } else {
                    index += 1;
                }
            }
            children.is_empty()
        }
        BlockContent::List(list) => {
            let mut item_index = 0;
            while item_index < list.items.len() {
                let item = &mut list.items[item_index];
                let mut child_index = 0;
                while child_index < item.children.len() {
                    if remove_leaves_in_range(&mut item.children[child_index], from, to, cursor) {
                        item.children.remove(child_index);
                    } else {
                        child_index += 1;
                    }
                }
                if item.children.is_empty() {
                    list.items.remove(item_index);
                } else {
                    item_index += 1;
                }
            }
            list.items.is_empty()
        }
        BlockContent::Table(grid) => {
            let mut changed = false;
            let mut rows = Vec::with_capacity(grid.rows.len());
            for row in &grid.rows {
                let mut row_changed = false;
                let mut cells = Vec::with_capacity(row.cells.len());
                for cell in &row.cells {
                    let mut updated_cell = cell.clone();
                    for paragraph in &mut updated_cell.paragraphs {
                        let index = *cursor;
                        *cursor += 1;
                        if (from..=to).contains(&index) {
                            *paragraph = Leaf::default();
                            row_changed = true;
                        }
                    }
                    cells.push(updated_cell);
                }
                if row_changed {
                    changed = true;
                    rows.push(Arc::new(TableRow::new(cells)));
                } else {
                    rows.push(Arc::clone(row));
                }
            }
            if changed {
                *grid = TableGrid::new(rows, grid.column_aligns.clone());
            }
            false
        }
        BlockContent::ThematicBreak | BlockContent::Opaque(_) => false,
    }
}

fn previous_block_leaf_end(blocks: &[Block], index: usize, caret: Position) -> Option<Position> {
    if caret.leaf > 0 {
        let leaf = caret.leaf - 1;
        let leaves = blocks[index].content.leaves();
        let target = leaves.get(leaf as usize)?;
        return Some(Position {
            leaf,
            offset: target.len(),
            ..caret
        });
    }
    let previous = index.checked_sub(1)?;
    let leaves = blocks[previous].content.leaves();
    let leaf = leaves.len().checked_sub(1)?;
    Some(Position {
        block: blocks[previous].id,
        leaf: leaf as u32,
        offset: leaves[leaf].len(),
    })
}

fn next_block_leaf_start(blocks: &[Block], index: usize, caret: Position) -> Option<Position> {
    let leaves = blocks[index].content.leaves();
    let leaf = caret.leaf as usize + 1;
    if leaf < leaves.len() {
        return Some(Position {
            leaf: leaf as u32,
            offset: 0,
            ..caret
        });
    }
    for block in &blocks[index + 1..] {
        if !block.content.leaves().is_empty() {
            return Some(Position {
                block: block.id,
                leaf: 0,
                offset: 0,
            });
        }
    }
    None
}

fn delete_backward_at_start(
    document: &SourceDocument,
    blocks: &mut Vec<Block>,
    caret: Position,
    double: &str,
) -> Result<Position, EditError> {
    let index = blocks
        .iter()
        .position(|block| block.id == caret.block)
        .ok_or(EditError::InvalidEdit)?;
    if matches!(blocks[index].content(), BlockContent::Table(_)) {
        return Ok(previous_block_leaf_end(blocks, index, caret).unwrap_or(caret));
    }
    if let Some(position) = lift_list_item(blocks, index, caret, double)? {
        return Ok(position);
    }
    if index == 0 && caret.leaf == 0 {
        return Ok(caret);
    }
    if caret.leaf > 0 {
        let previous = caret.leaf - 1;
        let previous_len = blocks[index]
            .content()
            .leaves()
            .get(previous as usize)
            .map(|leaf| leaf.len())
            .ok_or(EditError::InvalidEdit)?;
        let start = Position {
            leaf: previous,
            offset: previous_len,
            ..caret
        };
        return delete_range(document, blocks, start, caret);
    }
    let previous = index - 1;
    match blocks[previous].content() {
        BlockContent::Opaque(_) | BlockContent::ThematicBreak => {
            blocks.remove(previous);
            Ok(caret)
        }
        BlockContent::Table(_) => Err(EditError::InvalidEdit),
        _ => {
            let previous_leaves = blocks[previous].content.leaves();
            let Some(last) = previous_leaves.last() else {
                blocks.remove(previous);
                return Ok(caret);
            };
            let previous_leaf = (previous_leaves.len() - 1) as u32;
            let previous_len = last.len();
            let moving = blocks[index]
                .content()
                .leaves()
                .get(caret.leaf as usize)
                .copied()
                .cloned()
                .ok_or(EditError::InvalidEdit)?;
            let target = blocks[previous]
                .content_mut()
                .leaf_mut(previous_leaf)
                .ok_or(EditError::InvalidEdit)?;
            target.splice(previous_len..previous_len, moving)?;
            let current_leaf_count = blocks[index].content.leaves().len();
            if current_leaf_count <= 1 {
                blocks.remove(index);
            } else {
                remove_leaf_range(blocks[index].content_mut(), caret.leaf, caret.leaf);
            }
            Ok(Position {
                block: blocks[previous].id,
                leaf: previous_leaf,
                offset: previous_len,
            })
        }
    }
}

fn lift_list_item(
    blocks: &mut Vec<Block>,
    index: usize,
    caret: Position,
    double: &str,
) -> Result<Option<Position>, EditError> {
    let BlockContent::List(list) = blocks[index].content_mut() else {
        return Ok(None);
    };
    let mut base = 0u32;
    let mut item_index = None;
    for (position, item) in list.items.iter().enumerate() {
        let count = item
            .children
            .iter()
            .map(|child| child.leaves().len() as u32)
            .sum::<u32>();
        if caret.leaf >= base && caret.leaf < base + count {
            item_index = Some(position);
            break;
        }
        base += count;
    }
    let Some(item_index) = item_index else {
        return Ok(None);
    };
    let first_child_starts_item = matches!(
        list.items[item_index].children.first(),
        Some(BlockContent::Paragraph(_) | BlockContent::Heading { .. })
    );
    if caret.leaf != base || caret.offset != 0 || !first_child_starts_item {
        return Ok(None);
    }
    let suffix_items = list.items.split_off(item_index + 1);
    let item = list.items.pop().ok_or(EditError::InvalidEdit)?;
    let lifted: Vec<BlockContent> = item.children;
    let has_prefix = !list.items.is_empty();
    let suffix_block = if suffix_items.is_empty() {
        None
    } else {
        let suffix_start = if list.ordered {
            list.start.saturating_add(item_index as u32 + 1)
        } else {
            list.start
        };
        Some(Block::new(
            BlockContent::List(List {
                ordered: list.ordered,
                start: suffix_start,
                spread: list.spread,
                marker: list.marker,
                items: suffix_items,
            }),
            double.to_string(),
        ))
    };
    let mut new_blocks: Vec<Block> = lifted
        .into_iter()
        .map(|content| Block::new(content, double.to_string()))
        .collect();
    let caret_block = new_blocks.first().map(|block| block.id);
    if let Some(suffix_block) = suffix_block {
        new_blocks.push(suffix_block);
    }
    if has_prefix {
        blocks.splice(index + 1..index + 1, new_blocks);
    } else {
        blocks.remove(index);
        blocks.splice(index..index, new_blocks);
    }
    Ok(caret_block.map(|block| Position {
        block,
        leaf: 0,
        offset: 0,
    }))
}

fn delete_forward_at_end(
    document: &SourceDocument,
    blocks: &mut Vec<Block>,
    caret: Position,
) -> Result<Position, EditError> {
    let index = blocks
        .iter()
        .position(|block| block.id == caret.block)
        .ok_or(EditError::InvalidEdit)?;
    if matches!(blocks[index].content(), BlockContent::Table(_)) {
        return Ok(next_block_leaf_start(blocks, index, caret).unwrap_or(caret));
    }
    if caret.leaf as usize + 1 < blocks[index].content.leaves().len() {
        let next = Position {
            leaf: caret.leaf + 1,
            offset: 0,
            ..caret
        };
        return delete_range(document, blocks, caret, next);
    }
    if index + 1 >= blocks.len() {
        return Ok(caret);
    }
    let next = index + 1;
    match blocks[next].content() {
        BlockContent::Opaque(_) | BlockContent::ThematicBreak => {
            blocks.remove(next);
            Ok(caret)
        }
        BlockContent::Table(_) => Err(EditError::InvalidEdit),
        _ => {
            let moving = blocks[next]
                .content()
                .leaves()
                .first()
                .copied()
                .cloned()
                .ok_or(EditError::InvalidEdit)?;
            let target = blocks[index]
                .content_mut()
                .leaf_mut(caret.leaf)
                .ok_or(EditError::InvalidEdit)?;
            let offset = target.len();
            target.splice(offset..offset, moving)?;
            let next_leaf_count = blocks[next].content.leaves().len();
            if next_leaf_count <= 1 {
                blocks.remove(next);
            } else {
                remove_leaf_range(blocks[next].content_mut(), 0, 0);
            }
            Ok(caret)
        }
    }
}

fn insert_text(
    blocks: &mut Vec<Block>,
    mut caret: Position,
    stored_marks: Option<&[Mark]>,
    text: &str,
    double: &str,
) -> Result<Position, EditError> {
    let text: String = text
        .chars()
        .filter(|character| *character != OBJECT_REPLACEMENT)
        .collect();
    if text.is_empty() {
        return Ok(caret);
    }
    let in_code = blocks
        .iter()
        .find(|block| block.id == caret.block)
        .is_some_and(|block| matches!(block.content(), BlockContent::CodeBlock { .. }));
    if in_code {
        let leaf = leaf_mut_at(blocks, caret).ok_or(EditError::InvalidEdit)?;
        let length = text.len();
        leaf.splice(
            caret.offset..caret.offset,
            Leaf {
                text: text.clone(),
                ..Leaf::default()
            },
        )?;
        caret.offset += length;
        return Ok(caret);
    }
    let marks: Vec<Mark> = match stored_marks {
        Some(marks) => marks.to_vec(),
        None => {
            let leaf = leaf_at(blocks, caret).ok_or(EditError::InvalidEdit)?;
            leaf.marks_at(caret.offset)
                .into_iter()
                .filter(|mark| match mark {
                    Mark::Link { .. } | Mark::Code => leaf
                        .marks
                        .iter()
                        .filter(|span| &span.mark == mark)
                        .any(|span| {
                            span.range.start < caret.offset && span.range.end > caret.offset
                        }),
                    _ => true,
                })
                .collect()
        }
    };
    let mut first = true;
    for part in text.split('\n') {
        if !first {
            caret = split_block_at(blocks, caret, double)?;
        }
        first = false;
        if part.is_empty() {
            continue;
        }
        let inserted = leaf_with_marks(part, &marks);
        let length = inserted.text.len();
        let target = leaf_mut_at(blocks, caret).ok_or(EditError::InvalidEdit)?;
        target.splice(caret.offset..caret.offset, inserted)?;
        caret.offset += length;
    }
    Ok(caret)
}

fn leaf_with_marks(text: &str, marks: &[Mark]) -> Leaf {
    Leaf {
        text: text.to_string(),
        marks: marks
            .iter()
            .filter(|_| !text.is_empty())
            .map(|mark| crate::document::MarkSpan {
                range: 0..text.len(),
                mark: mark.clone(),
            })
            .collect(),
        atoms: Vec::new(),
        align: None,
    }
}

fn split_block_at(
    blocks: &mut Vec<Block>,
    caret: Position,
    double: &str,
) -> Result<Position, EditError> {
    let index = blocks
        .iter()
        .position(|block| block.id == caret.block)
        .ok_or(EditError::InvalidEdit)?;
    if let Some(position) = lift_empty_item(blocks, index, caret, double)? {
        return Ok(position);
    }
    match blocks[index].content_mut() {
        BlockContent::Paragraph(leaf) => {
            let suffix = leaf.slice(caret.offset..leaf.len())?;
            leaf.splice(caret.offset..leaf.len(), Leaf::default())?;
            let block = Block::new(BlockContent::Paragraph(suffix), double.to_string());
            let id = block.id;
            blocks.insert(index + 1, block);
            Ok(Position {
                block: id,
                leaf: 0,
                offset: 0,
            })
        }
        BlockContent::Heading { level: _, text } => {
            let suffix = text.slice(caret.offset..text.len())?;
            text.splice(caret.offset..text.len(), Leaf::default())?;
            let block = Block::new(BlockContent::Paragraph(suffix), double.to_string());
            let id = block.id;
            blocks.insert(index + 1, block);
            Ok(Position {
                block: id,
                leaf: 0,
                offset: 0,
            })
        }
        BlockContent::CodeBlock { text, .. } => {
            text.splice(
                caret.offset..caret.offset,
                Leaf {
                    text: "\n".to_string(),
                    ..Leaf::default()
                },
            )?;
            Ok(Position {
                offset: caret.offset + 1,
                ..caret
            })
        }
        BlockContent::Quote(_) | BlockContent::List(_) | BlockContent::Table(_) => {
            let (_, caret_leaf, caret_offset) =
                split_content(blocks[index].content_mut(), caret.leaf, caret.offset)?;
            Ok(Position {
                block: caret.block,
                leaf: caret_leaf,
                offset: caret_offset,
            })
        }
        BlockContent::ThematicBreak | BlockContent::Opaque(_) => Err(EditError::InvalidEdit),
    }
}

fn lift_empty_item(
    blocks: &mut Vec<Block>,
    index: usize,
    caret: Position,
    double: &str,
) -> Result<Option<Position>, EditError> {
    let BlockContent::List(list) = blocks[index].content_mut() else {
        return Ok(None);
    };
    let mut base = 0u32;
    let mut item_index = None;
    for (position, item) in list.items.iter().enumerate() {
        let count = item
            .children
            .iter()
            .map(|child| child.leaves().len() as u32)
            .sum::<u32>();
        if caret.leaf >= base && caret.leaf < base + count {
            item_index = Some(position);
            break;
        }
        base += count;
    }
    let Some(item_index) = item_index else {
        return Ok(None);
    };
    let empty = list.items[item_index]
        .children
        .iter()
        .all(|child| match child {
            BlockContent::Paragraph(leaf) => leaf.text.is_empty(),
            _ => false,
        });
    if !empty || caret.offset != 0 {
        return Ok(None);
    }
    if list.items.len() == 1 {
        *blocks[index].content_mut() = BlockContent::Paragraph(Leaf::default());
        return Ok(Some(Position {
            block: caret.block,
            leaf: 0,
            offset: 0,
        }));
    }
    let suffix_items = list.items.split_off(item_index + 1);
    list.items.pop();
    let has_prefix = !list.items.is_empty();
    let suffix_block = if suffix_items.is_empty() {
        None
    } else {
        let suffix_start = if list.ordered {
            list.start.saturating_add(item_index as u32 + 1)
        } else {
            list.start
        };
        Some(Block::new(
            BlockContent::List(List {
                ordered: list.ordered,
                start: suffix_start,
                spread: list.spread,
                marker: list.marker,
                items: suffix_items,
            }),
            double.to_string(),
        ))
    };
    let block = Block::new(BlockContent::Paragraph(Leaf::default()), double.to_string());
    let id = block.id;
    let mut new_blocks = vec![block];
    if let Some(suffix_block) = suffix_block {
        new_blocks.push(suffix_block);
    }
    if has_prefix {
        blocks.splice(index + 1..index + 1, new_blocks);
    } else {
        blocks.remove(index);
        blocks.splice(index..index, new_blocks);
    }
    Ok(Some(Position {
        block: id,
        leaf: 0,
        offset: 0,
    }))
}

fn split_content(
    content: &mut BlockContent,
    leaf: u32,
    offset: usize,
) -> Result<(Option<BlockContent>, u32, usize), EditError> {
    match content {
        BlockContent::Paragraph(target) => {
            let suffix = target.slice(offset..target.len())?;
            target.splice(offset..target.len(), Leaf::default())?;
            Ok((Some(BlockContent::Paragraph(suffix)), leaf + 1, 0))
        }
        BlockContent::Heading { text, .. } => {
            let suffix = text.slice(offset..text.len())?;
            text.splice(offset..text.len(), Leaf::default())?;
            Ok((Some(BlockContent::Paragraph(suffix)), leaf + 1, 0))
        }
        BlockContent::CodeBlock { text, .. } => {
            text.splice(
                offset..offset,
                Leaf {
                    text: "\n".to_string(),
                    ..Leaf::default()
                },
            )?;
            Ok((None, leaf, offset + 1))
        }
        BlockContent::Quote(children) => {
            let (child_index, local_leaf) =
                locate_child(children, leaf).ok_or(EditError::InvalidEdit)?;
            let base: u32 = children[..child_index]
                .iter()
                .map(|child| child.leaves().len() as u32)
                .sum();
            let (sibling, caret_leaf, caret_offset) =
                split_content(&mut children[child_index], local_leaf, offset)?;
            if let Some(sibling) = sibling {
                children.insert(child_index + 1, sibling);
            }
            Ok((None, base + caret_leaf, caret_offset))
        }
        BlockContent::List(list) => {
            let (item_index, local_leaf) = locate_item(list, leaf)?;
            let base: u32 = list.items[..item_index]
                .iter()
                .map(|item| {
                    item.children
                        .iter()
                        .map(|child| child.leaves().len() as u32)
                        .sum::<u32>()
                })
                .sum();
            let (child_index, child_leaf) =
                locate_child(&list.items[item_index].children, local_leaf)
                    .ok_or(EditError::InvalidEdit)?;
            let child_base: u32 = list.items[item_index].children[..child_index]
                .iter()
                .map(|child| child.leaves().len() as u32)
                .sum();
            let (sibling, caret_leaf, caret_offset) = split_content(
                &mut list.items[item_index].children[child_index],
                child_leaf,
                offset,
            )?;
            if let Some(sibling) = sibling {
                let item = &mut list.items[item_index];
                let tail: Vec<BlockContent> = item.children.drain(child_index + 1..).collect();
                let mut new_children = vec![sibling];
                new_children.extend(tail);
                let checked = item.checked;
                list.items.insert(
                    item_index + 1,
                    ListItem {
                        checked,
                        children: new_children,
                    },
                );
            }
            Ok((None, base + child_base + caret_leaf, caret_offset))
        }
        BlockContent::Table(grid) => {
            let mut remaining = leaf;
            for row_index in 0..grid.rows.len() {
                let row_leaves: u32 = grid
                    .rows
                    .get(row_index)
                    .map(|row| {
                        row.cells
                            .iter()
                            .map(|cell| cell.paragraphs.len() as u32)
                            .sum()
                    })
                    .unwrap_or(0);
                if remaining >= row_leaves {
                    remaining -= row_leaves;
                    continue;
                }
                let row = grid.row_mut(row_index).ok_or(EditError::InvalidEdit)?;
                for cell in &mut row.cells {
                    for paragraph_index in 0..cell.paragraphs.len() {
                        if remaining == 0 {
                            let target = &mut cell.paragraphs[paragraph_index];
                            let suffix = target.slice(offset..target.len())?;
                            target.splice(offset..target.len(), Leaf::default())?;
                            cell.paragraphs.insert(paragraph_index + 1, suffix);
                            grid.invalidate_layout_cache();
                            return Ok((None, leaf + 1, 0));
                        }
                        remaining -= 1;
                    }
                }
            }
            Err(EditError::InvalidEdit)
        }
        BlockContent::ThematicBreak | BlockContent::Opaque(_) => Err(EditError::InvalidEdit),
    }
}

fn locate_child(children: &[BlockContent], leaf: u32) -> Option<(usize, u32)> {
    let mut base = 0u32;
    for (index, child) in children.iter().enumerate() {
        let count = child.leaves().len() as u32;
        if leaf >= base && leaf < base + count {
            return Some((index, leaf - base));
        }
        base += count;
    }
    None
}

fn locate_item(list: &List, leaf: u32) -> Result<(usize, u32), EditError> {
    let mut base = 0u32;
    for (index, item) in list.items.iter().enumerate() {
        let count: u32 = item
            .children
            .iter()
            .map(|child| child.leaves().len() as u32)
            .sum();
        if leaf >= base && leaf < base + count {
            return Ok((index, leaf - base));
        }
        base += count;
    }
    Err(EditError::InvalidEdit)
}

fn toggle_quote(
    blocks: &mut Vec<Block>,
    first: usize,
    last: usize,
    double: &str,
) -> Result<Position, EditError> {
    if first > last || last >= blocks.len() {
        return Err(EditError::InvalidEdit);
    }
    let all_quotes = blocks[first..=last]
        .iter()
        .all(|block| matches!(block.content(), BlockContent::Quote(_)));
    if all_quotes {
        let mut replacements = Vec::new();
        for block in blocks[first..=last].iter() {
            let BlockContent::Quote(children) = block.content() else {
                continue;
            };
            if children.is_empty() {
                replacements.push(block.with_content(BlockContent::Paragraph(Leaf::default())));
                continue;
            }
            for (index, child) in children.iter().enumerate() {
                if index == 0 {
                    replacements.push(block.with_content(child.clone()));
                } else {
                    replacements.push(Block::new(child.clone(), double.to_string()));
                }
            }
        }
        let caret_block = replacements
            .first()
            .map(|block| block.id)
            .ok_or(EditError::InvalidEdit)?;
        blocks.splice(first..=last, replacements);
        Ok(Position {
            block: caret_block,
            leaf: 0,
            offset: 0,
        })
    } else {
        let contents: Vec<BlockContent> = blocks[first..=last]
            .iter()
            .map(|block| block.content().clone())
            .collect();
        let block = blocks[first].with_content(BlockContent::Quote(contents));
        let id = block.id;
        blocks.splice(first..=last, vec![block]);
        Ok(Position {
            block: id,
            leaf: 0,
            offset: 0,
        })
    }
}

fn list_matches(list: &List, list_type: ListType) -> bool {
    match list_type {
        ListType::Bullet => !list.ordered && list.items.iter().all(|item| item.checked.is_none()),
        ListType::Ordered => list.ordered,
        ListType::Task => !list.ordered && list.items.iter().any(|item| item.checked.is_some()),
    }
}

fn toggle_list(
    blocks: &mut Vec<Block>,
    first: usize,
    last: usize,
    list_type: ListType,
    double: &str,
) -> Result<Position, EditError> {
    if first > last || last >= blocks.len() {
        return Err(EditError::InvalidEdit);
    }
    let all_match = blocks[first..=last]
        .iter()
        .all(|block| match block.content() {
            BlockContent::List(list) => list_matches(list, list_type),
            _ => false,
        });
    if all_match {
        let mut replacements = Vec::new();
        for block in blocks[first..=last].iter() {
            let BlockContent::List(list) = block.content() else {
                continue;
            };
            let mut pending: Vec<BlockContent> = Vec::new();
            for item in &list.items {
                pending.extend(item.children.iter().cloned());
            }
            if pending.is_empty() {
                pending.push(BlockContent::Paragraph(Leaf::default()));
            }
            for (index, content) in pending.into_iter().enumerate() {
                if index == 0 {
                    replacements.push(block.with_content(content));
                } else {
                    replacements.push(Block::new(content, double.to_string()));
                }
            }
        }
        let caret_block = replacements
            .first()
            .map(|block| block.id)
            .ok_or(EditError::InvalidEdit)?;
        blocks.splice(first..=last, replacements);
        Ok(Position {
            block: caret_block,
            leaf: 0,
            offset: 0,
        })
    } else {
        let items: Vec<ListItem> = blocks[first..=last]
            .iter()
            .map(|block| ListItem {
                checked: match list_type {
                    ListType::Task => Some(false),
                    ListType::Bullet | ListType::Ordered => None,
                },
                children: vec![block.content().clone()],
            })
            .collect();
        let list = List {
            ordered: matches!(list_type, ListType::Ordered),
            start: 1,
            spread: false,
            marker: if matches!(list_type, ListType::Ordered) {
                '.'
            } else {
                '-'
            },
            items,
        };
        let block = blocks[first].with_content(BlockContent::List(list));
        let id = block.id;
        blocks.splice(first..=last, vec![block]);
        Ok(Position {
            block: id,
            leaf: 0,
            offset: 0,
        })
    }
}

fn insert_fragment(
    blocks: &mut Vec<Block>,
    mut caret: Position,
    fragments: Vec<BlockContent>,
    double: &str,
) -> Result<Position, EditError> {
    if fragments.is_empty() {
        return Ok(caret);
    }
    let in_code = blocks
        .iter()
        .find(|block| block.id == caret.block)
        .is_some_and(|block| matches!(block.content(), BlockContent::CodeBlock { .. }));
    if in_code {
        let text = fragments
            .iter()
            .map(|content| {
                content
                    .leaves()
                    .iter()
                    .map(|leaf| leaf.text.as_str())
                    .collect::<Vec<&str>>()
                    .join("\n")
            })
            .collect::<Vec<String>>()
            .join("\n\n");
        let inserted = Leaf::plain(&text);
        let length = inserted.text.len();
        let target = leaf_mut_at(blocks, caret).ok_or(EditError::InvalidEdit)?;
        target.splice(caret.offset..caret.offset, inserted)?;
        caret.offset += length;
        return Ok(caret);
    }
    if let (1, BlockContent::Paragraph(leaf)) = (fragments.len(), &fragments[0]) {
        let inserted = leaf.clone();
        let length = inserted.text.len();
        let target = leaf_mut_at(blocks, caret).ok_or(EditError::InvalidEdit)?;
        target.splice(caret.offset..caret.offset, inserted)?;
        caret.offset += length;
        return Ok(caret);
    }
    let index = blocks
        .iter()
        .position(|block| block.id == caret.block)
        .ok_or(EditError::InvalidEdit)?;
    let suffix = match blocks[index].content_mut() {
        BlockContent::Paragraph(leaf) => {
            let suffix = leaf.slice(caret.offset..leaf.len())?;
            leaf.splice(caret.offset..leaf.len(), Leaf::default())?;
            Some(BlockContent::Paragraph(suffix))
        }
        BlockContent::Heading { text, .. } => {
            let suffix = text.slice(caret.offset..text.len())?;
            text.splice(caret.offset..text.len(), Leaf::default())?;
            Some(BlockContent::Paragraph(suffix))
        }
        _ => None,
    };
    let mut inserted: Vec<Block> = fragments
        .into_iter()
        .map(|content| Block::new(content, double.to_string()))
        .collect();
    let last_block = inserted.last().map(|block| block.id);
    if let Some(suffix) = suffix {
        inserted.push(Block::new(suffix, double.to_string()));
    }
    blocks.splice(index + 1..index + 1, inserted);
    let Some(last_block) = last_block else {
        return Ok(caret);
    };
    let Some(last) = blocks.iter().find(|block| block.id == last_block) else {
        return Ok(caret);
    };
    let leaves = last.content.leaves();
    let leaf_count = leaves.len();
    let Some(last_leaf) = leaves.last() else {
        return Ok(caret);
    };
    Ok(Position {
        block: last_block,
        leaf: leaf_count.saturating_sub(1) as u32,
        offset: last_leaf.len(),
    })
}

fn mark_covers(
    document: &SourceDocument,
    block: BlockId,
    leaf: u32,
    range: &std::ops::Range<usize>,
    mark: &Mark,
) -> bool {
    document
        .block(block)
        .and_then(|block| block.content.leaf(leaf))
        .is_some_and(|leaf| {
            leaf.marks.iter().any(|span| {
                &span.mark == mark && span.range.start <= range.start && span.range.end >= range.end
            })
        })
}

fn build_transaction(
    document: &SourceDocument,
    blocks: Vec<Block>,
    selection_before: Selection,
    selection_after: Selection,
) -> Result<Transaction, EditError> {
    crate::contracts::record_full_block_scan();
    let old = &document.blocks;
    let mut prefix = 0;
    while prefix < old.len() && prefix < blocks.len() && same_block(&old[prefix], &blocks[prefix]) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len().saturating_sub(prefix)
        && suffix < blocks.len().saturating_sub(prefix)
        && same_block(
            &old[old.len() - 1 - suffix],
            &blocks[blocks.len() - 1 - suffix],
        )
    {
        suffix += 1;
    }
    let removed = old[prefix..old.len() - suffix].to_vec();
    let inserted = blocks[prefix..blocks.len() - suffix].to_vec();
    let selection_after = clamp_selection(&blocks, selection_after)
        .or_else(|| {
            inserted.first().map(|block| {
                Selection::caret(Position {
                    block: block.id,
                    leaf: 0,
                    offset: 0,
                })
            })
        })
        .unwrap_or(selection_after);
    Ok(Transaction {
        at: prefix,
        removed,
        inserted,
        extra_splices: Vec::new(),
        selection_before,
        selection_after,
    })
}

fn same_block(left: &Block, right: &Block) -> bool {
    if left.id != right.id {
        return false;
    }
    let same_gap =
        Arc::ptr_eq(&left.gap_before, &right.gap_before) || left.gap_before == right.gap_before;
    if !same_gap || left.source != right.source {
        return false;
    }
    let same_content = Arc::ptr_eq(&left.content, &right.content) || left.content == right.content;
    if !same_content {
        return false;
    }
    match (&left.baseline, &right.baseline) {
        (Some(left_baseline), Some(right_baseline)) => {
            Arc::ptr_eq(left_baseline, right_baseline) || left_baseline == right_baseline
        }
        (None, None) => true,
        _ => false,
    }
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut clamped = offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}

fn clamp_position(blocks: &[Block], position: Position) -> Option<Position> {
    let block = blocks.iter().find(|block| block.id == position.block)?;
    let leaves = block.content.leaves();
    let leaf = leaves.get(position.leaf as usize)?;
    Some(Position {
        block: block.id,
        leaf: position.leaf,
        offset: clamp_char_boundary(&leaf.text, position.offset),
    })
}

fn clamp_selection(blocks: &[Block], selection: Selection) -> Option<Selection> {
    let head = clamp_position(blocks, selection.head)?;
    let anchor = if selection.is_collapsed() {
        head
    } else {
        clamp_position(blocks, selection.anchor).unwrap_or(head)
    };
    Some(Selection { anchor, head })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::MarkSpan;
    use crate::markdown_writer::serialize;
    use crate::parse::parse_document;

    fn open(source: &str) -> SourceDocument {
        let mut document = parse_document(source).expect("document parses");
        document
            .ensure_editable_leaf()
            .expect("document gains an editable leaf");
        document
    }

    fn position(document: &SourceDocument, block: usize, leaf: u32, offset: usize) -> Position {
        Position {
            block: document.blocks[block].id,
            leaf,
            offset,
        }
    }

    fn run(
        document: &mut SourceDocument,
        selection: Selection,
        stored_marks: Option<&[Mark]>,
        operation: EditOperation,
    ) -> Transaction {
        let transaction =
            plan(document, &selection, stored_marks, operation).expect("operation plans");
        apply(document, &transaction, true).expect("operation applies");
        transaction
    }

    fn first_leaf(document: &SourceDocument) -> &Leaf {
        document.blocks[0]
            .content()
            .leaves()
            .first()
            .copied()
            .expect("block has a leaf")
    }

    #[test]
    fn typing_inherits_marks_except_link_and_code_end() {
        let source = "**ab** [c](https://example.com) `d`\n";
        for (offset, expected) in [
            (2usize, Some(Mark::Bold)),
            (
                4,
                Some(Mark::Link {
                    href: String::new(),
                    title: None,
                }),
            ),
            (6, Some(Mark::Code)),
        ] {
            let document = open(source);
            let selection = Selection::caret(position(&document, 0, 0, offset));
            let transaction = plan(
                &document,
                &selection,
                None,
                EditOperation::InsertText("x".to_string()),
            )
            .expect("insert plans");
            let leaf = transaction.inserted[0]
                .content()
                .leaves()
                .first()
                .copied()
                .expect("inserted leaf");
            let marks = leaf.marks_at(offset + 1);
            match expected {
                Some(Mark::Link { .. }) => {
                    assert!(marks.iter().all(|mark| !matches!(mark, Mark::Link { .. })))
                }
                Some(Mark::Code) => assert!(marks.iter().all(|mark| !matches!(mark, Mark::Code))),
                Some(mark) => assert!(marks.contains(&mark), "missing {mark:?} at {offset}"),
                None => {}
            }
        }
        let document = open("**ab** [c](https://example.com) `d`\n");
        let selection = Selection::caret(position(&document, 0, 0, 2));
        let transaction = plan(
            &document,
            &selection,
            None,
            EditOperation::InsertText("x".to_string()),
        )
        .expect("insert plans");
        let leaf = transaction.inserted[0].content.leaves()[0].clone();
        assert!(leaf.marks_at(3).contains(&Mark::Bold));
    }

    #[test]
    fn stored_marks_apply_to_inserted_text() {
        let document = open("plain\n");
        let selection = Selection::caret(position(&document, 0, 0, 2));
        let transaction = plan(
            &document,
            &selection,
            Some(&[Mark::Italic]),
            EditOperation::InsertText("xy".to_string()),
        )
        .expect("insert plans");
        let leaf = transaction.inserted[0].content.leaves()[0].clone();
        assert_eq!(leaf.text, "plxyain");
        assert_eq!(
            leaf.marks,
            vec![MarkSpan {
                range: 2..4,
                mark: Mark::Italic
            }]
        );
    }

    #[test]
    fn typing_in_an_empty_document_does_not_add_leading_blank_lines() {
        let mut document = open("");
        let selection = Selection::caret(position(&document, 0, 0, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::InsertText("hi".to_string()),
        );
        assert_eq!(serialize(&document).expect("serialize"), "hi");
    }

    #[test]
    fn backspace_deletes_whole_grapheme_cluster() {
        let mut document = open("a👍🏽e\u{301}\n");
        let selection = Selection::caret(position(&document, 0, 0, first_leaf(&document).len()));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(first_leaf(&document).text, "a👍🏽");
        let selection = Selection::caret(position(&document, 0, 0, first_leaf(&document).len()));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(first_leaf(&document).text, "a");
    }

    #[test]
    fn enter_splits_paragraph_heading_and_list_item() {
        let mut document = open("para\n");
        let selection = Selection::caret(position(&document, 0, 0, 2));
        run(&mut document, selection, None, EditOperation::SplitBlock);
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(first_leaf(&document).text, "pa");
        assert_eq!(document.blocks[1].content.leaves()[0].text, "ra");

        let mut document = open("# heading\n");
        let selection = Selection::caret(position(&document, 0, 0, 4));
        run(&mut document, selection, None, EditOperation::SplitBlock);
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::Heading { level: 1, .. }
        ));
        assert_eq!(document.blocks[1].content.leaves()[0].text, "ing");

        let mut document = open("- one\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        run(&mut document, selection, None, EditOperation::SplitBlock);
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].children[0].leaves()[0].text, "o");
        assert_eq!(list.items[1].children[0].leaves()[0].text, "ne");
    }

    #[test]
    fn enter_in_empty_list_item_lifts_to_paragraph() {
        let mut document = open("- a\n- \n");
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items.len(), 2);
        assert!(list.items[1].children[0].leaves()[0].text.is_empty());
        let selection = Selection::caret(position(&document, 0, 1, 0));
        run(&mut document, selection, None, EditOperation::SplitBlock);
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items.len(), 1);
        let BlockContent::Paragraph(leaf) = document.blocks[1].content() else {
            panic!("expected paragraph");
        };
        assert!(leaf.text.is_empty());
    }

    #[test]
    fn enter_in_code_block_inserts_newline() {
        let mut document = open("```\nab\n```\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        run(&mut document, selection, None, EditOperation::SplitBlock);
        let BlockContent::CodeBlock { text, .. } = document.blocks[0].content() else {
            panic!("expected code block");
        };
        assert_eq!(text.text, "a\nb");
    }

    #[test]
    fn backspace_at_block_start_merges_with_previous_text_block() {
        let mut document = open("one\n\ntwo\n");
        let selection = Selection::caret(position(&document, 1, 0, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(document.blocks.len(), 1);
        assert_eq!(first_leaf(&document).text, "onetwo");
    }

    #[test]
    fn backspace_after_opaque_block_removes_it() {
        let mut document = open("---\n\ntext\n");
        let selection = Selection::caret(position(&document, 1, 0, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(document.blocks.len(), 1);
        assert_eq!(first_leaf(&document).text, "text");
    }

    #[test]
    fn cross_block_selection_delete_merges_endpoints() {
        let mut document = open("one\n\ntwo\n\nthree\n");
        let selection = Selection {
            anchor: position(&document, 0, 0, 1),
            head: position(&document, 2, 0, 2),
        };
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(document.blocks.len(), 1);
        assert_eq!(first_leaf(&document).text, "oree");
    }

    #[test]
    fn cross_table_selection_delete_is_rejected() {
        let document = open("| a | b |\n|---|---|\n| c | d |\n\nparagraph\n");
        let selection = Selection {
            anchor: position(&document, 0, 1, 0),
            head: position(&document, 1, 0, 0),
        };
        let result = plan(
            &document,
            &selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert!(matches!(result, Err(EditError::InvalidEdit)));
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(document.blocks[0].content.leaves()[1].text, "b");
        assert_eq!(document.blocks[1].content.leaves()[0].text, "paragraph");
    }

    #[test]
    fn toggle_mark_on_selection() {
        let mut document = open("abc\n");
        let identity = document.blocks[0].id;
        let selection = Selection {
            anchor: position(&document, 0, 0, 0),
            head: position(&document, 0, 0, 3),
        };
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleMark(Mark::Bold),
        );
        let leaf = document.blocks[0].content.leaves()[0].clone();
        assert!(
            leaf.marks
                .iter()
                .any(|span| span.mark == Mark::Bold && span.range == (0..3))
        );
        assert_eq!(document.blocks[0].id, identity);
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleMark(Mark::Bold),
        );
        let leaf = document.blocks[0].content.leaves()[0].clone();
        assert!(leaf.marks.iter().all(|span| span.mark != Mark::Bold));
    }

    #[test]
    fn superscript_and_subscript_are_exclusive() {
        let mut document = open("x2\n");
        let selection = Selection {
            anchor: position(&document, 0, 0, 0),
            head: position(&document, 0, 0, 2),
        };
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleMark(Mark::Superscript),
        );
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleMark(Mark::Subscript),
        );
        let leaf = document.blocks[0].content.leaves()[0].clone();
        assert!(leaf.marks.iter().all(|span| span.mark != Mark::Superscript));
        assert!(leaf.marks.iter().any(|span| span.mark == Mark::Subscript));
    }

    #[test]
    fn set_heading_and_toggle_lists_and_quote() {
        let mut document = open("a\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        run(
            &mut document,
            selection,
            None,
            EditOperation::SetBlockType(BlockType::Heading(2)),
        );
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::Heading { level: 2, .. }
        ));
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleList(ListType::Bullet),
        );
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::List(_)
        ));
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleList(ListType::Bullet),
        );
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::Heading { level: 2, .. }
        ));
        run(&mut document, selection, None, EditOperation::ToggleQuote);
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::Quote(_)
        ));
        run(&mut document, selection, None, EditOperation::ToggleQuote);
        assert!(matches!(
            document.blocks[0].content(),
            BlockContent::Heading { level: 2, .. }
        ));
    }

    #[test]
    fn toggle_task_flips_checked() {
        let mut document = open("- [ ] a\n");
        let block = document.blocks[0].id;
        let selection = Selection::caret(position(&document, 0, 0, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleTask { block, leaf: 0 },
        );
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items[0].checked, Some(true));
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleTask { block, leaf: 0 },
        );
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items[0].checked, Some(false));
    }

    #[test]
    fn insert_fragment_inline_and_multi_block() {
        let mut document = open("ab\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        run(
            &mut document,
            selection,
            None,
            EditOperation::InsertFragment(vec![BlockContent::Paragraph(Leaf {
                text: "X".to_string(),
                ..Leaf::default()
            })]),
        );
        assert_eq!(first_leaf(&document).text, "aXb");

        let mut document = open("ab\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        run(
            &mut document,
            selection,
            None,
            EditOperation::InsertFragment(vec![
                BlockContent::Paragraph(Leaf {
                    text: "X".to_string(),
                    ..Leaf::default()
                }),
                BlockContent::Paragraph(Leaf {
                    text: "Y".to_string(),
                    ..Leaf::default()
                }),
            ]),
        );
        let texts: Vec<&str> = document
            .blocks
            .iter()
            .map(|block| block.content.leaves()[0].text.as_str())
            .collect();
        assert_eq!(texts, vec!["a", "X", "Y", "b"]);
    }

    #[test]
    fn transaction_apply_and_reverse_restore_blocks() {
        let mut document = open("abc\n");
        let original = serialize(&document).expect("document serializes");
        let selection = Selection::caret(position(&document, 0, 0, 3));
        let transaction = plan(
            &document,
            &selection,
            None,
            EditOperation::InsertText("x".to_string()),
        )
        .expect("insert plans");
        apply(&mut document, &transaction, true).expect("applies forward");
        assert_eq!(first_leaf(&document).text, "abcx");
        apply(&mut document, &transaction, false).expect("applies backward");
        assert_eq!(first_leaf(&document).text, "abc");
        assert_eq!(serialize(&document).expect("document serializes"), original);
    }

    #[test]
    fn apply_rejects_mismatched_block_ids() {
        let mut document = open("abc\n");
        let selection = Selection::caret(position(&document, 0, 0, 3));
        let mut transaction = plan(
            &document,
            &selection,
            None,
            EditOperation::InsertText("x".to_string()),
        )
        .expect("insert plans");
        if let Some(block) = transaction.removed.first_mut() {
            block.id = BlockId::next();
        }
        assert_eq!(
            apply(&mut document, &transaction, true),
            Err(EditError::InvalidEdit)
        );
    }

    #[test]
    fn edited_block_keeps_id_gap_source_and_baseline() {
        let document = open("lead\n\nabc\n");
        let selection = Selection::caret(position(&document, 1, 0, 1));
        let transaction = plan(
            &document,
            &selection,
            None,
            EditOperation::InsertText("x".to_string()),
        )
        .expect("insert plans");
        let original = &document.blocks[1];
        let edited = &transaction.inserted[0];
        assert_eq!(edited.id, original.id);
        assert_eq!(edited.gap_before.as_ref(), original.gap_before.as_ref());
        assert_eq!(edited.source, original.source);
        assert_eq!(edited.baseline, original.baseline);
    }

    #[test]
    fn word_and_grapheme_movement_cross_leaves() {
        let document = open("ab\n\ncd\n");
        let start_second = position(&document, 1, 0, 0);
        let backward = move_position(
            &document,
            start_second,
            Direction::Backward,
            Granularity::Grapheme,
        );
        assert_eq!(backward.block, document.blocks[0].id);
        assert_eq!(backward.offset, 2);
        let forward = move_position(
            &document,
            position(&document, 0, 0, 0),
            Direction::Forward,
            Granularity::Word,
        );
        assert_eq!(forward.offset, 2);
        let leaf_forward = move_position(
            &document,
            position(&document, 0, 0, 0),
            Direction::Forward,
            Granularity::Leaf,
        );
        assert_eq!(leaf_forward.offset, 2);
        let document_end = move_position(
            &document,
            position(&document, 0, 0, 0),
            Direction::Forward,
            Granularity::Document,
        );
        assert_eq!(document_end.block, document.blocks[1].id);
        assert_eq!(document_end.offset, 2);
    }

    #[test]
    fn selected_text_joins_leaves_and_blocks() {
        let document = open("a![x](y)b\n\ncd\n");
        let selection = Selection {
            anchor: position(&document, 0, 0, 0),
            head: position(&document, 1, 0, 1),
        };
        let text = selected_text(&document, &selection);
        assert_eq!(text, "ab\n\nc");
        let ranges = selection_ranges(&document, &selection);
        assert_eq!(ranges.len(), 2);
        assert!(!text.contains(OBJECT_REPLACEMENT));
    }

    #[test]
    fn backspace_at_table_cell_start_moves_caret_without_editing() {
        let mut document = open("| a | b |\n| --- | --- |\n| c | d |\n");
        let block = document.blocks[0].id;
        let selection = Selection::caret(position(&document, 0, 1, 0));
        let transaction = run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert!(transaction.removed.is_empty());
        assert!(transaction.inserted.is_empty());
        assert_eq!(
            transaction.selection_after.head,
            Position {
                block,
                leaf: 0,
                offset: 1
            }
        );
        assert_eq!(document.blocks.len(), 1);
        let texts: Vec<&str> = document.blocks[0]
            .content()
            .leaves()
            .iter()
            .map(|leaf| leaf.text.as_str())
            .collect();
        assert_eq!(texts, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn backspace_at_first_table_cell_start_moves_to_previous_block() {
        let mut document = open("para\n\n| a | b |\n| --- | --- |\n");
        let selection = Selection::caret(position(&document, 1, 0, 0));
        let transaction = run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert!(transaction.removed.is_empty());
        assert!(transaction.inserted.is_empty());
        assert_eq!(
            transaction.selection_after.head,
            position(&document, 0, 0, 4)
        );
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(document.blocks[1].content.leaves()[0].text, "a");
        assert_eq!(document.blocks[1].content.leaves()[1].text, "b");
    }

    #[test]
    fn backspace_in_list_item_second_paragraph_merges_within_item() {
        let mut document = open("- one\n\n  two\n");
        let selection = Selection::caret(position(&document, 0, 1, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        let BlockContent::List(list) = document.blocks[0].content() else {
            panic!("expected list");
        };
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].children.len(), 1);
        assert_eq!(list.items[0].children[0].leaves()[0].text, "onetwo");
    }

    #[test]
    fn delete_at_table_cell_end_moves_caret_without_editing() {
        let mut document = open("| a | b |\n| --- | --- |\n| c | d |\n\ntail\n");
        let selection = Selection::caret(position(&document, 0, 0, 1));
        let transaction = run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Forward, Granularity::Grapheme),
        );
        assert!(transaction.removed.is_empty());
        assert!(transaction.inserted.is_empty());
        assert_eq!(
            transaction.selection_after.head,
            position(&document, 0, 1, 0)
        );
        let last = document.blocks[0].content.leaves().len() as u32 - 1;
        let len = document.blocks[0].content.leaves()[last as usize].len();
        let selection = Selection::caret(position(&document, 0, last, len));
        let transaction = run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Forward, Granularity::Grapheme),
        );
        assert!(transaction.removed.is_empty());
        assert!(transaction.inserted.is_empty());
        assert_eq!(
            transaction.selection_after.head,
            position(&document, 1, 0, 0)
        );
        let texts: Vec<&str> = document.blocks[0]
            .content()
            .leaves()
            .iter()
            .map(|leaf| leaf.text.as_str())
            .collect();
        assert_eq!(texts, vec!["a", "b", "c", "d"]);
        assert_eq!(document.blocks[1].content.leaves()[0].text, "tail");
    }

    #[test]
    fn deleting_rectangular_table_selection_clears_only_highlighted_cells() {
        let mut document = open(include_str!("../tests/fixtures/complex-html-table.md"));
        let table_index = document
            .blocks
            .iter()
            .position(|block| matches!(block.content(), BlockContent::Table(_)))
            .expect("fixture has a table");
        let block = document.blocks[table_index].id;
        let original: Vec<Leaf> = document.blocks[table_index]
            .content()
            .leaves()
            .iter()
            .map(|leaf| (*leaf).clone())
            .collect();
        let anchor = original
            .iter()
            .position(|leaf| leaf.text == "固定")
            .expect("fixture has 固定") as u32;
        let head = original
            .iter()
            .position(|leaf| leaf.text == "近景")
            .expect("fixture has 近景") as u32;
        let selection = Selection {
            anchor: Position {
                block,
                leaf: anchor,
                offset: 0,
            },
            head: Position {
                block,
                leaf: head,
                offset: original[head as usize].len(),
            },
        };
        let expected = crate::table::cell_selection(&document, &selection)
            .expect("cell rectangle")
            .1;
        assert!(expected.contains(&5) && expected.contains(&7));
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        let leaves = document.blocks[table_index].content.leaves();
        for (index, leaf) in leaves.iter().enumerate() {
            if expected.contains(&(index as u32)) {
                assert!(leaf.text.is_empty(), "leaf {index} not cleared");
                assert!(leaf.marks.is_empty(), "leaf {index} keeps marks");
                assert!(leaf.atoms.is_empty(), "leaf {index} keeps atoms");
            } else {
                assert_eq!(leaf.text, original[index].text, "leaf {index} changed");
                assert_eq!(
                    leaf.marks, original[index].marks,
                    "leaf {index} marks changed"
                );
            }
        }
        assert!(matches!(
            document.blocks[table_index].content(),
            BlockContent::Table(_)
        ));
    }

    #[test]
    fn toggling_quote_and_list_on_crlf_document_keeps_crlf_gaps() {
        let mut document = open("> a\r\n>\r\n> b\r\n");
        let selection = Selection::caret(position(&document, 0, 0, 0));
        run(&mut document, selection, None, EditOperation::ToggleQuote);
        let output = serialize(&document).expect("document serializes");
        assert_eq!(output, "a\r\n\r\nb\r\n");
        assert!(!output.replace("\r\n", "").contains('\n'));

        let mut document = open("- a\r\n\r\n  b\r\n");
        let selection = Selection::caret(position(&document, 0, 0, 0));
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleList(ListType::Bullet),
        );
        let output = serialize(&document).expect("document serializes");
        assert_eq!(output, "a\r\n\r\nb\r\n");
        assert!(!output.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn deleting_across_list_items_preserves_prior_empty_item_and_merges_target_leaf() {
        let mut document = open("- \n- alpha\n- beta\n- gamma\n");
        let block = document.blocks[0].id;
        let selection = Selection {
            anchor: Position {
                block,
                leaf: 1,
                offset: 2,
            },
            head: Position {
                block,
                leaf: 2,
                offset: 2,
            },
        };
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        let texts: Vec<String> = document.blocks[0]
            .content()
            .leaves()
            .into_iter()
            .map(|leaf| leaf.text.clone())
            .collect();
        assert_eq!(texts, vec!["", "alta", "gamma"]);
    }

    #[test]
    fn selection_ranges_excludes_unselected_leaves_in_multi_leaf_block() {
        let mut document = open(
            "- first
- second
- third
",
        );
        let block = document.blocks[0].id;
        let selection = Selection {
            anchor: Position {
                block,
                leaf: 1,
                offset: 1,
            },
            head: Position {
                block,
                leaf: 1,
                offset: 4,
            },
        };
        assert_eq!(
            selection_ranges(&document, &selection),
            vec![(block, 1, 1..4)]
        );
        assert_eq!(selected_text(&document, &selection), "eco");
        run(
            &mut document,
            selection,
            None,
            EditOperation::ToggleMark(Mark::Bold),
        );
        let leaves = document.blocks[0].content().leaves();
        assert!(leaves[0].marks.is_empty());
        assert_eq!(leaves[1].marks.len(), 1);
        assert_eq!(leaves[1].marks[0].range, 1..4);
        assert!(leaves[2].marks.is_empty());
    }

    #[test]
    fn cross_block_delete_preserves_unselected_trailing_list_items() {
        let mut document = open(
            "intro

- first
- second
- third
",
        );
        let selection = Selection {
            anchor: Position {
                block: document.blocks[0].id,
                leaf: 0,
                offset: 2,
            },
            head: Position {
                block: document.blocks[1].id,
                leaf: 0,
                offset: 2,
            },
        };
        run(
            &mut document,
            selection,
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(document.blocks[0].content().leaves()[0].text, "inrst");
        let remaining: Vec<String> = document.blocks[1]
            .content()
            .leaves()
            .into_iter()
            .map(|leaf| leaf.text.clone())
            .collect();
        assert_eq!(remaining, vec!["second", "third"]);
    }

    #[test]
    fn insert_fragment_into_code_block_strips_object_replacement() {
        let mut document = open("```\nab\n```\n");
        let caret = Position {
            block: document.blocks[0].id,
            leaf: 0,
            offset: 1,
        };
        let fragment =
            crate::parse::parse_fragment("x ![alt](img.png) y").expect("fragment parses");
        let after = run(
            &mut document,
            Selection::caret(caret),
            None,
            EditOperation::InsertFragment(fragment),
        );
        let leaf = &document.blocks[0].content().leaves()[0];
        assert_eq!(leaf.text, "ax  yb");
        assert!(!leaf.text.contains(OBJECT_REPLACEMENT));
        assert!(leaf.atoms.is_empty());
        assert_eq!(after.selection_after.head.offset, 5);
    }

    #[test]
    fn backspace_at_start_of_first_list_item_in_first_block_lifts_item() {
        let mut document = open("- first\n- second\n");
        let caret = Position {
            block: document.blocks[0].id,
            leaf: 0,
            offset: 0,
        };
        let after = run(
            &mut document,
            Selection::caret(caret),
            None,
            EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
        );
        assert_eq!(document.blocks.len(), 2);
        let BlockContent::Paragraph(lifted) = document.blocks[0].content() else {
            panic!("expected lifted paragraph");
        };
        assert_eq!(lifted.text, "first");
        assert_eq!(after.selection_after.head.block, document.blocks[0].id);
        assert_eq!(after.selection_after.head.leaf, 0);
        assert_eq!(after.selection_after.head.offset, 0);
        let BlockContent::List(remaining) = document.blocks[1].content() else {
            panic!("expected remaining list");
        };
        assert_eq!(remaining.items.len(), 1);
    }
}
