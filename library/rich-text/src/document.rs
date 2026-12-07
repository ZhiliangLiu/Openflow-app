use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use crate::contracts::EditError;

pub(crate) const LEAF_INDEX_LIMIT: u32 = 1 << 20;
pub(crate) const OBJECT_REPLACEMENT: char = '\u{FFFC}';

static NEXT_BLOCK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct BlockId(pub(crate) u64);

impl BlockId {
    pub(crate) fn next() -> BlockId {
        BlockId(NEXT_BLOCK_ID.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

pub(crate) fn leaf_key(block: BlockId, leaf: u32) -> u64 {
    (block.0 << 20) | u64::from(leaf)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub(crate) fn double(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n\n",
            LineEnding::CrLf => "\r\n\r\n",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SourceDocument {
    pub(crate) original: String,
    pub(crate) blocks: Vec<Block>,
    pub(crate) trailing: String,
    pub(crate) line_ending: LineEnding,
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub(crate) id: BlockId,
    pub(crate) gap_before: String,
    pub(crate) source: Option<std::ops::Range<usize>>,
    pub(crate) baseline: Option<Arc<BlockContent>>,
    pub(crate) content: BlockContent,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BlockContent {
    Paragraph(Leaf),
    Heading {
        level: u8,
        text: Leaf,
    },
    CodeBlock {
        fence: Option<String>,
        info: String,
        text: Leaf,
    },
    Quote(Vec<BlockContent>),
    List(List),
    Table(TableGrid),
    ThematicBreak,
    Opaque(Opaque),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Leaf {
    pub(crate) text: String,
    pub(crate) marks: Vec<MarkSpan>,
    pub(crate) atoms: Vec<Atom>,
    pub(crate) align: Option<Align>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MarkSpan {
    pub(crate) range: std::ops::Range<usize>,
    pub(crate) mark: Mark,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mark {
    Bold,
    Italic,
    Strike,
    Code,
    Underline,
    Highlight,
    Superscript,
    Subscript,
    Link { href: String, title: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Atom {
    pub(crate) src: String,
    pub(crate) alt: String,
    pub(crate) title: Option<String>,
    pub(crate) width: Option<String>,
    pub(crate) height: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct List {
    pub(crate) ordered: bool,
    pub(crate) start: u32,
    pub(crate) spread: bool,
    pub(crate) marker: char,
    pub(crate) items: Vec<ListItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListItem {
    pub(crate) checked: Option<bool>,
    pub(crate) children: Vec<BlockContent>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableGrid {
    pub(crate) rows: Vec<TableRow>,
    pub(crate) column_aligns: Vec<Option<Align>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableRow {
    pub(crate) cells: Vec<TableCell>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableCell {
    pub(crate) header: bool,
    pub(crate) row_span: u32,
    pub(crate) col_span: u32,
    pub(crate) col_widths: Option<Vec<u32>>,
    pub(crate) align: Option<Align>,
    pub(crate) paragraphs: Vec<Leaf>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Opaque {
    pub(crate) reason: OpaqueReason,
    pub(crate) raw: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpaqueReason {
    FrontMatter,
    Definition,
    Footnote,
    RawHtml,
    InlineHtml,
    LegacyTable,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position {
    pub(crate) block: BlockId,
    pub(crate) leaf: u32,
    pub(crate) offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) anchor: Position,
    pub(crate) head: Position,
}

impl Leaf {
    pub(crate) fn plain(text: &str) -> Leaf {
        Leaf {
            text: text
                .replace("\r\n", "\n")
                .chars()
                .filter(|character| *character != OBJECT_REPLACEMENT)
                .collect(),
            marks: Vec::new(),
            atoms: Vec::new(),
            align: None,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.text.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn marks_at(&self, offset: usize) -> Vec<Mark> {
        let Some((start, end)) = self.character_at(offset) else {
            return Vec::new();
        };
        self.marks
            .iter()
            .filter(|span| span.range.start <= start && span.range.end >= end)
            .map(|span| span.mark.clone())
            .filter(|mark| offset != 0 || !matches!(mark, Mark::Link { .. } | Mark::Code))
            .collect()
    }

    fn character_at(&self, offset: usize) -> Option<(usize, usize)> {
        if offset > self.text.len() || !self.text.is_char_boundary(offset) {
            return None;
        }
        if offset == 0 {
            let end = self
                .text
                .char_indices()
                .nth(1)
                .map(|(index, _)| index)
                .unwrap_or(self.text.len());
            return (!self.text.is_empty()).then_some((0, end));
        }
        let (start, _) = self.text[..offset].char_indices().next_back()?;
        Some((start, offset))
    }

    pub(crate) fn slice(&self, range: std::ops::Range<usize>) -> Result<Leaf, EditError> {
        if range.start > range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return Err(EditError::InvalidEdit);
        }
        let mut marks = Vec::new();
        for span in &self.marks {
            let start = span.range.start.max(range.start);
            let end = span.range.end.min(range.end);
            if start < end {
                marks.push(MarkSpan {
                    range: start - range.start..end - range.start,
                    mark: span.mark.clone(),
                });
            }
        }
        let before = self.text[..range.start].matches(OBJECT_REPLACEMENT).count();
        let inside = self.text[range.clone()].matches(OBJECT_REPLACEMENT).count();
        let atoms = self
            .atoms
            .iter()
            .skip(before)
            .take(inside)
            .cloned()
            .collect();
        Ok(Leaf {
            text: self.text[range.clone()].to_string(),
            marks,
            atoms,
            align: self.align,
        })
    }

    pub(crate) fn splice(
        &mut self,
        range: std::ops::Range<usize>,
        insert: Leaf,
    ) -> Result<(), EditError> {
        if range.start > range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return Err(EditError::InvalidEdit);
        }
        let before = self.text[..range.start].matches(OBJECT_REPLACEMENT).count();
        let removed = self.text[range.clone()].matches(OBJECT_REPLACEMENT).count();
        let atom_end = (before + removed).min(self.atoms.len());
        let atom_start = before.min(atom_end);
        self.atoms
            .splice(atom_start..atom_end, insert.atoms.iter().cloned());
        let delta = insert.text.len() as isize - range.len() as isize;
        let map = |position: usize| -> usize {
            if position <= range.start {
                position
            } else if position >= range.end {
                (position as isize + delta).max(0) as usize
            } else {
                range.start
            }
        };
        for span in &mut self.marks {
            span.range.start = map(span.range.start);
            span.range.end = map(span.range.end);
        }
        let offset = range.start;
        self.text.replace_range(range, &insert.text);
        self.marks
            .extend(insert.marks.into_iter().map(|span| MarkSpan {
                range: span.range.start + offset..span.range.end + offset,
                mark: span.mark,
            }));
        self.normalize_marks();
        Ok(())
    }

    pub(crate) fn set_mark(
        &mut self,
        range: std::ops::Range<usize>,
        mark: Mark,
        enabled: bool,
    ) -> Result<(), EditError> {
        if range.start > range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return Err(EditError::InvalidEdit);
        }
        if enabled {
            let opposite = match mark {
                Mark::Superscript => Some(Mark::Subscript),
                Mark::Subscript => Some(Mark::Superscript),
                _ => None,
            };
            if let Some(opposite) = opposite {
                self.remove_mark(range.clone(), &opposite);
            }
            self.marks.push(MarkSpan { range, mark });
        } else {
            self.remove_mark(range, &mark);
        }
        self.normalize_marks();
        Ok(())
    }

    fn remove_mark(&mut self, range: std::ops::Range<usize>, mark: &Mark) {
        let mut marks = Vec::new();
        for span in self.marks.drain(..) {
            if &span.mark != mark || span.range.end <= range.start || span.range.start >= range.end
            {
                marks.push(span);
                continue;
            }
            if span.range.start < range.start {
                marks.push(MarkSpan {
                    range: span.range.start..range.start,
                    mark: span.mark.clone(),
                });
            }
            if span.range.end > range.end {
                marks.push(MarkSpan {
                    range: range.end..span.range.end,
                    mark: span.mark,
                });
            }
        }
        self.marks = marks;
    }

    fn normalize_marks(&mut self) {
        self.marks.retain(|span| span.range.start < span.range.end);
        self.marks
            .sort_by_key(|span| (span.range.start, span.range.end));
        let mut normalized: Vec<MarkSpan> = Vec::new();
        for span in self.marks.drain(..) {
            if let Some(last) = normalized.last_mut()
                && last.mark == span.mark
                && span.range.start <= last.range.end
            {
                last.range.end = last.range.end.max(span.range.end);
                continue;
            }
            normalized.push(span);
        }
        self.marks = normalized;
    }
}

impl BlockContent {
    pub(crate) fn leaves(&self) -> Vec<&Leaf> {
        let mut leaves = Vec::new();
        self.collect_leaves(&mut leaves);
        leaves
    }

    fn collect_leaves<'content>(&'content self, leaves: &mut Vec<&'content Leaf>) {
        match self {
            BlockContent::Paragraph(leaf)
            | BlockContent::Heading { text: leaf, .. }
            | BlockContent::CodeBlock { text: leaf, .. } => leaves.push(leaf),
            BlockContent::Quote(children) => {
                for child in children {
                    child.collect_leaves(leaves);
                }
            }
            BlockContent::List(list) => {
                for item in &list.items {
                    for child in &item.children {
                        child.collect_leaves(leaves);
                    }
                }
            }
            BlockContent::Table(grid) => {
                for row in &grid.rows {
                    for cell in &row.cells {
                        for paragraph in &cell.paragraphs {
                            leaves.push(paragraph);
                        }
                    }
                }
            }
            BlockContent::ThematicBreak | BlockContent::Opaque(_) => {}
        }
    }

    pub(crate) fn leaf_mut(&mut self, index: u32) -> Option<&mut Leaf> {
        let mut remaining = index;
        self.leaf_mut_inner(&mut remaining)
    }

    fn leaf_mut_inner(&mut self, remaining: &mut u32) -> Option<&mut Leaf> {
        match self {
            BlockContent::Paragraph(leaf)
            | BlockContent::Heading { text: leaf, .. }
            | BlockContent::CodeBlock { text: leaf, .. } => {
                if *remaining == 0 {
                    Some(leaf)
                } else {
                    *remaining -= 1;
                    None
                }
            }
            BlockContent::Quote(children) => {
                for child in children {
                    if let Some(leaf) = child.leaf_mut_inner(remaining) {
                        return Some(leaf);
                    }
                }
                None
            }
            BlockContent::List(list) => {
                for item in &mut list.items {
                    for child in &mut item.children {
                        if let Some(leaf) = child.leaf_mut_inner(remaining) {
                            return Some(leaf);
                        }
                    }
                }
                None
            }
            BlockContent::Table(grid) => {
                for row in &mut grid.rows {
                    for cell in &mut row.cells {
                        for paragraph in &mut cell.paragraphs {
                            if *remaining == 0 {
                                return Some(paragraph);
                            }
                            *remaining -= 1;
                        }
                    }
                }
                None
            }
            BlockContent::ThematicBreak | BlockContent::Opaque(_) => None,
        }
    }
}

impl Block {
    pub(crate) fn new(content: BlockContent, gap_before: String) -> Block {
        Block {
            id: BlockId::next(),
            gap_before,
            source: None,
            baseline: None,
            content,
        }
    }

    pub(crate) fn with_content(&self, content: BlockContent) -> Block {
        Block {
            id: self.id,
            gap_before: self.gap_before.clone(),
            source: self.source.clone(),
            baseline: self.baseline.clone(),
            content,
        }
    }

    pub(crate) fn is_pristine(&self) -> bool {
        self.source.is_some() && self.baseline.as_deref() == Some(&self.content)
    }

    pub(crate) fn is_empty_paragraph(&self) -> bool {
        matches!(&self.content, BlockContent::Paragraph(leaf) if leaf.text.is_empty())
    }
}

impl Selection {
    pub(crate) fn caret(position: Position) -> Selection {
        Selection {
            anchor: position,
            head: position,
        }
    }

    pub(crate) fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
}

impl SourceDocument {
    pub(crate) fn index_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.iter().position(|block| block.id == id)
    }

    pub(crate) fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub(crate) fn leaf(&self, position: Position) -> Option<&Leaf> {
        self.block(position.block)?
            .content
            .leaves()
            .get(position.leaf as usize)
            .copied()
    }

    pub(crate) fn compare(&self, left: Position, right: Position) -> Option<Ordering> {
        let left_index = self.index_of(left.block)?;
        let right_index = self.index_of(right.block)?;
        Some(
            left_index
                .cmp(&right_index)
                .then(left.leaf.cmp(&right.leaf))
                .then(left.offset.cmp(&right.offset)),
        )
    }

    pub(crate) fn ordered(&self, selection: &Selection) -> Option<(Position, Position)> {
        match self.compare(selection.anchor, selection.head)? {
            Ordering::Less | Ordering::Equal => Some((selection.anchor, selection.head)),
            Ordering::Greater => Some((selection.head, selection.anchor)),
        }
    }

    pub(crate) fn first_position(&self) -> Option<Position> {
        self.blocks.iter().find_map(|block| {
            (!block.content.leaves().is_empty()).then_some(Position {
                block: block.id,
                leaf: 0,
                offset: 0,
            })
        })
    }

    pub(crate) fn last_position(&self) -> Option<Position> {
        self.blocks.iter().rev().find_map(|block| {
            let leaves = block.content.leaves();
            let leaf = leaves.len().checked_sub(1)?;
            Some(Position {
                block: block.id,
                leaf: leaf as u32,
                offset: leaves[leaf].text.len(),
            })
        })
    }

    pub(crate) fn replace_blocks(
        &mut self,
        at: usize,
        remove: usize,
        mut insert: Vec<Block>,
    ) -> Result<Vec<Block>, EditError> {
        if at > self.blocks.len() || at + remove > self.blocks.len() {
            return Err(EditError::InvalidEdit);
        }
        let leading = if at == 0 {
            self.blocks.first().map(|block| block.gap_before.clone())
        } else {
            None
        };
        let removed: Vec<Block> = self.blocks.drain(at..at + remove).collect();
        let inserted = insert.len();
        if let Some(leading) = leading
            && let Some(first) = insert.first_mut()
        {
            first.gap_before = leading;
        }
        self.blocks.splice(at..at, insert);
        if at == 0
            && remove == 0
            && inserted > 0
            && let Some(kept) = self.blocks.get_mut(inserted)
        {
            kept.gap_before = self.line_ending.double().to_string();
        }
        Ok(removed)
    }

    pub(crate) fn reassemble(
        &self,
        write_edited: impl Fn(&BlockContent) -> Result<String, EditError>,
    ) -> Result<String, EditError> {
        let leading = self
            .blocks
            .first()
            .map(|block| block.gap_before.as_str())
            .unwrap_or("");
        let mut output = String::new();
        let mut emitted = false;
        for block in &self.blocks {
            if block.is_empty_paragraph() {
                continue;
            }
            output.push_str(if emitted { &block.gap_before } else { leading });
            if block.is_pristine() {
                let range = block.source.clone().ok_or(EditError::InvalidEdit)?;
                output.push_str(self.original.get(range).ok_or(EditError::InvalidEdit)?);
            } else {
                output.push_str(&write_edited(&block.content)?);
            }
            emitted = true;
        }
        output.push_str(&self.trailing);
        Ok(output)
    }

    pub(crate) fn has_legacy_table(&self) -> bool {
        self.blocks.iter().any(|block| {
            matches!(
                &block.content,
                BlockContent::Opaque(Opaque {
                    reason: OpaqueReason::LegacyTable,
                    ..
                })
            )
        })
    }

    pub(crate) fn ensure_editable_leaf(&mut self) -> Result<(), EditError> {
        if self
            .blocks
            .iter()
            .all(|block| block.content.leaves().is_empty())
        {
            self.replace_blocks(
                self.blocks.len(),
                0,
                vec![Block::new(
                    BlockContent::Paragraph(Leaf::default()),
                    self.line_ending.double().to_string(),
                )],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(text: &str) -> Leaf {
        Leaf {
            text: text.to_string(),
            ..Leaf::default()
        }
    }

    #[test]
    fn leaf_splice_keeps_marks_and_atoms() {
        let mut value = leaf("ab\u{FFFC}cd");
        value.atoms.push(Atom {
            src: "one.png".to_string(),
            alt: String::new(),
            title: None,
            width: None,
            height: None,
        });
        value
            .set_mark(0..value.len(), Mark::Bold, true)
            .expect("mark applies");
        value
            .splice(
                2..2,
                Leaf {
                    text: "🦀\u{FFFC}".to_string(),
                    atoms: vec![Atom {
                        src: "two.png".to_string(),
                        alt: "two".to_string(),
                        title: None,
                        width: None,
                        height: None,
                    }],
                    ..Leaf::default()
                },
            )
            .expect("splice applies");
        assert_eq!(value.text, "ab🦀\u{FFFC}\u{FFFC}cd");
        assert_eq!(value.atoms.len(), 2);
        assert_eq!(value.atoms[0].src, "two.png");
        assert_eq!(value.atoms[1].src, "one.png");
        assert_eq!(value.marks.len(), 1);
        assert_eq!(value.marks[0].range, 0..value.text.len());
    }

    #[test]
    fn leaf_slice_rejects_non_char_boundaries() {
        let value = leaf("中文🦀");
        assert!(value.slice(1..3).is_err());
        assert!(value.slice(0..4).is_err());
        assert!(value.slice(0..value.len() + 1).is_err());
        assert_eq!(value.slice(3..6).expect("slice works").text, "文");
    }

    #[test]
    fn set_mark_keeps_super_and_subscript_exclusive() {
        let mut value = leaf("x2");
        value
            .set_mark(0..2, Mark::Superscript, true)
            .expect("mark applies");
        value
            .set_mark(0..2, Mark::Subscript, true)
            .expect("mark applies");
        assert!(
            !value
                .marks
                .iter()
                .any(|span| span.mark == Mark::Superscript)
        );
        assert!(value.marks.iter().any(|span| span.mark == Mark::Subscript));
    }

    #[test]
    fn replace_blocks_moves_leading_gap_to_new_first_block() {
        let mut document = SourceDocument {
            original: "lead\n\none\n\ntwo\n".to_string(),
            blocks: vec![
                Block::new(BlockContent::Paragraph(leaf("one")), "lead\n\n".to_string()),
                Block::new(BlockContent::Paragraph(leaf("two")), "\n\n".to_string()),
            ],
            trailing: "\n".to_string(),
            line_ending: LineEnding::Lf,
        };
        let removed = document
            .replace_blocks(
                0,
                0,
                vec![Block::new(
                    BlockContent::Paragraph(leaf("zero")),
                    String::new(),
                )],
            )
            .expect("replace works");
        assert!(removed.is_empty());
        assert_eq!(document.blocks[0].gap_before, "lead\n\n");
        assert_eq!(document.blocks[1].gap_before, "\n\n");
        assert_eq!(document.blocks[2].gap_before, "\n\n");
    }
}
