use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use crate::contracts::{EditError, ReferenceCatalog, ReferenceCategory, ReferenceDisposition};

pub(crate) const LEAF_INDEX_LIMIT: u32 = 1 << 20;
pub(crate) const OBJECT_REPLACEMENT: char = '\u{FFFC}';

static NEXT_BLOCK_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_CONTENT_REVISION: AtomicU64 = AtomicU64::new(1);
static NEXT_TABLE_ROW_REVISION: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_content_revision() -> u64 {
    NEXT_CONTENT_REVISION.fetch_add(1, AtomicOrdering::Relaxed)
}

pub(crate) fn next_table_row_revision() -> u64 {
    NEXT_TABLE_ROW_REVISION.fetch_add(1, AtomicOrdering::Relaxed)
}

pub(crate) fn content_fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3u64);
    }
    hash
}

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
    pub(crate) plain: bool,
    block_index: HashMap<BlockId, usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct SerializedBlock {
    pub(crate) text: Arc<str>,
    pub(crate) fingerprint: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub(crate) id: BlockId,
    pub(crate) gap_before: Arc<str>,
    pub(crate) source: Option<std::ops::Range<usize>>,
    pub(crate) baseline: Option<Arc<BlockContent>>,
    pub(crate) content: Arc<BlockContent>,
    pub(crate) content_revision: u64,
    pub(crate) serialized_cache: Option<SerializedBlock>,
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

#[derive(Clone, Debug)]
pub(crate) struct TableGrid {
    pub(crate) rows: Vec<Arc<TableRow>>,
    pub(crate) column_aligns: Vec<Option<Align>>,
    layout_cache: Arc<OnceLock<Result<Arc<crate::table::TableLayoutIndex>, EditError>>>,
}

impl PartialEq for TableGrid {
    fn eq(&self, other: &Self) -> bool {
        if self.column_aligns != other.column_aligns || self.rows.len() != other.rows.len() {
            return false;
        }
        self.rows
            .iter()
            .zip(&other.rows)
            .all(|(left, right)| Arc::ptr_eq(left, right) || left == right)
    }
}

impl TableGrid {
    pub(crate) fn new(rows: Vec<Arc<TableRow>>, column_aligns: Vec<Option<Align>>) -> TableGrid {
        TableGrid {
            rows,
            column_aligns,
            layout_cache: Arc::new(OnceLock::new()),
        }
    }

    pub(crate) fn from_rows(rows: Vec<TableRow>, column_aligns: Vec<Option<Align>>) -> TableGrid {
        TableGrid::new(rows.into_iter().map(Arc::new).collect(), column_aligns)
    }

    pub(crate) fn layout_index(&self) -> Result<Arc<crate::table::TableLayoutIndex>, EditError> {
        self.layout_cache
            .get_or_init(|| crate::table::build_table_layout_index(self).map(Arc::new))
            .clone()
    }

    pub(crate) fn invalidate_layout_cache(&mut self) {
        self.layout_cache = Arc::new(OnceLock::new());
    }

    pub(crate) fn row_mut(&mut self, index: usize) -> Option<&mut TableRow> {
        let row_arc = self.rows.get_mut(index)?;
        let row = Arc::make_mut(row_arc);
        row.bump_revision();
        Some(row)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TableRow {
    pub(crate) cells: Vec<TableCell>,
    pub(crate) revision: u64,
}

impl PartialEq for TableRow {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells
    }
}

impl TableRow {
    pub(crate) fn new(cells: Vec<TableCell>) -> TableRow {
        TableRow {
            cells,
            revision: next_table_row_revision(),
        }
    }

    pub(crate) fn bump_revision(&mut self) {
        self.revision = next_table_row_revision();
    }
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

    pub(crate) fn has_leaves(&self) -> bool {
        self.any_leaf()
    }

    pub(crate) fn leaf_count(&self) -> usize {
        if let BlockContent::Table(grid) = self
            && let Ok(index) = grid.layout_index()
        {
            return index.leaf_to_cell.len();
        }
        let mut count = 0;
        self.visit_leaves(&mut |_| count += 1);
        count
    }

    pub(crate) fn leaf(&self, index: u32) -> Option<&Leaf> {
        let mut remaining = index;
        self.leaf_inner(&mut remaining)
    }

    pub(crate) fn visit_leaves(&self, visit: &mut impl FnMut(&Leaf)) {
        match self {
            BlockContent::Paragraph(leaf)
            | BlockContent::Heading { text: leaf, .. }
            | BlockContent::CodeBlock { text: leaf, .. } => visit(leaf),
            BlockContent::Quote(children) => {
                for child in children {
                    child.visit_leaves(visit);
                }
            }
            BlockContent::List(list) => {
                for item in &list.items {
                    for child in &item.children {
                        child.visit_leaves(visit);
                    }
                }
            }
            BlockContent::Table(grid) => {
                for row in &grid.rows {
                    for cell in &row.cells {
                        for paragraph in &cell.paragraphs {
                            visit(paragraph);
                        }
                    }
                }
            }
            BlockContent::ThematicBreak | BlockContent::Opaque(_) => {}
        }
    }

    fn any_leaf(&self) -> bool {
        match self {
            BlockContent::Paragraph(_)
            | BlockContent::Heading { .. }
            | BlockContent::CodeBlock { .. } => true,
            BlockContent::Quote(children) => children.iter().any(BlockContent::any_leaf),
            BlockContent::List(list) => list
                .items
                .iter()
                .any(|item| item.children.iter().any(BlockContent::any_leaf)),
            BlockContent::Table(grid) => grid
                .rows
                .iter()
                .any(|row| row.cells.iter().any(|cell| !cell.paragraphs.is_empty())),
            BlockContent::ThematicBreak | BlockContent::Opaque(_) => false,
        }
    }

    fn leaf_inner(&self, remaining: &mut u32) -> Option<&Leaf> {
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
                    if let Some(leaf) = child.leaf_inner(remaining) {
                        return Some(leaf);
                    }
                }
                None
            }
            BlockContent::List(list) => {
                for item in &list.items {
                    for child in &item.children {
                        if let Some(leaf) = child.leaf_inner(remaining) {
                            return Some(leaf);
                        }
                    }
                }
                None
            }
            BlockContent::Table(grid) => {
                if let Ok(index) = grid.layout_index() {
                    let target = *remaining as usize;
                    if let Some(&(row_index, cell_index)) = index.leaf_to_cell.get(target) {
                        let range = index
                            .cell_leaf_ranges
                            .get(row_index)
                            .and_then(|row| row.get(cell_index))?;
                        let paragraph_index = target.checked_sub(range.start as usize)?;
                        return grid
                            .rows
                            .get(row_index)?
                            .cells
                            .get(cell_index)?
                            .paragraphs
                            .get(paragraph_index);
                    }
                    *remaining = remaining.saturating_sub(index.leaf_to_cell.len() as u32);
                    return None;
                }
                for row in &grid.rows {
                    for cell in &row.cells {
                        for paragraph in &cell.paragraphs {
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
                if let Ok(index) = grid.layout_index() {
                    let target = *remaining as usize;
                    if let Some(&(row_index, cell_index)) = index.leaf_to_cell.get(target) {
                        let range = index
                            .cell_leaf_ranges
                            .get(row_index)
                            .and_then(|row| row.get(cell_index))?;
                        let paragraph_index = target.checked_sub(range.start as usize)?;
                        let row = grid.row_mut(row_index)?;
                        return row.cells.get_mut(cell_index)?.paragraphs.get_mut(paragraph_index);
                    }
                    *remaining = remaining.saturating_sub(index.leaf_to_cell.len() as u32);
                    return None;
                }
                for row_arc in &mut grid.rows {
                    let row_leaves: u32 = row_arc
                        .cells
                        .iter()
                        .map(|cell| cell.paragraphs.len() as u32)
                        .sum();
                    if *remaining >= row_leaves {
                        *remaining -= row_leaves;
                        continue;
                    }
                    let row = Arc::make_mut(row_arc);
                    row.bump_revision();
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
            gap_before: Arc::from(gap_before),
            source: None,
            baseline: None,
            content: Arc::new(content),
            content_revision: next_content_revision(),
            serialized_cache: None,
        }
    }

    pub(crate) fn from_parsed(
        content: Arc<BlockContent>,
        gap_before: Arc<str>,
        source: Option<Range<usize>>,
    ) -> Block {
        Block {
            id: BlockId::next(),
            gap_before,
            source,
            baseline: Some(content.clone()),
            content,
            content_revision: next_content_revision(),
            serialized_cache: None,
        }
    }

    pub(crate) fn with_content(&self, content: BlockContent) -> Block {
        Block {
            id: self.id,
            gap_before: self.gap_before.clone(),
            source: self.source.clone(),
            baseline: self.baseline.clone(),
            content: Arc::new(content),
            content_revision: next_content_revision(),
            serialized_cache: None,
        }
    }

    pub(crate) fn content(&self) -> &BlockContent {
        &self.content
    }

    pub(crate) fn content_mut(&mut self) -> &mut BlockContent {
        self.content_revision = next_content_revision();
        self.serialized_cache = None;
        Arc::make_mut(&mut self.content)
    }

    pub(crate) fn is_pristine(&self) -> bool {
        self.source.is_some()
            && self
                .baseline
                .as_ref()
                .is_some_and(|baseline| Arc::ptr_eq(baseline, &self.content))
    }

    pub(crate) fn is_empty_paragraph(&self) -> bool {
        matches!(self.content.as_ref(), BlockContent::Paragraph(leaf) if leaf.text.is_empty())
    }

    pub(crate) fn set_serialized_cache(&mut self, text: String) {
        let fingerprint = content_fingerprint(text.as_bytes());
        self.serialized_cache = Some(SerializedBlock {
            text: Arc::from(text),
            fingerprint,
        });
    }

    pub(crate) fn body_len(&self, original: &str) -> Option<usize> {
        if self.is_empty_paragraph() {
            return Some(0);
        }
        if self.is_pristine() {
            let range = self.source.as_ref()?;
            return original.get(range.clone()).map(str::len);
        }
        self.serialized_cache.as_ref().map(|cached| cached.text.len())
    }

    pub(crate) fn body_fingerprint(&self, original: &str) -> Option<u64> {
        if self.is_empty_paragraph() {
            return Some(0);
        }
        if self.is_pristine() {
            let range = self.source.as_ref()?;
            let slice = original.get(range.clone())?;
            return Some(content_fingerprint(slice.as_bytes()));
        }
        self.serialized_cache.as_ref().map(|cached| cached.fingerprint)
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

const MAX_REFERENCE_SOURCE_LENGTH: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectedReference {
    pub(crate) source: Range<usize>,
    pub(crate) coordinate: Range<usize>,
    pub(crate) visual: Range<usize>,
    pub(crate) raw: String,
    pub(crate) display: String,
    pub(crate) category: ReferenceCategory,
    pub(crate) disposition: ReferenceDisposition,
    pub(crate) accessibility_label: String,
    pub(crate) interactive: bool,
    pub(crate) open_hint: Option<String>,
    pub(crate) anchor: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ProjectedObject {
    Atom {
        coordinate: Range<usize>,
        atom: Atom,
    },
    Reference(ProjectedReference),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LeafProjection {
    pub(crate) text: String,
    pub(crate) visual: String,
    pub(crate) marks: Vec<MarkSpan>,
    pub(crate) objects: Vec<ProjectedObject>,
    pub(crate) references: Vec<ProjectedReference>,
}

enum LeafEvent {
    Atom {
        source: Range<usize>,
        atom: Atom,
    },
    Reference {
        source: Range<usize>,
        raw: String,
        display: String,
        category: ReferenceCategory,
        disposition: ReferenceDisposition,
        accessibility_label: String,
        interactive: bool,
        open_hint: Option<String>,
        anchor: bool,
    },
}

pub(crate) fn scan_reference_spans(
    text: &str,
    code_ranges: &[Range<usize>],
) -> Vec<(Range<usize>, String)> {
    let mut spans = Vec::new();
    let mut search_from = 0;
    while search_from < text.len() {
        let Some(found) = text[search_from..].find("@{") else {
            break;
        };
        let start = search_from + found;
        let mut cursor = start + 2;
        let mut valid = true;
        while cursor < text.len() {
            let Some(character) = text[cursor..].chars().next() else {
                valid = false;
                break;
            };
            if character == '}' {
                break;
            }
            if character.is_whitespace()
                || character == '{'
                || character == '@'
                || character == '`'
                || character == OBJECT_REPLACEMENT
            {
                valid = false;
                break;
            }
            cursor += character.len_utf8();
            if cursor - start > MAX_REFERENCE_SOURCE_LENGTH {
                valid = false;
                break;
            }
        }
        if valid && cursor > start + 2 && cursor < text.len() && text[cursor..].starts_with('}') {
            let end = cursor + 1;
            let range = start..end;
            let inside_code = code_ranges
                .iter()
                .any(|code| code.start <= start && code.end >= end);
            if !inside_code {
                spans.push((range.clone(), text[range].to_string()));
            }
            search_from = end;
            continue;
        }
        search_from = start + 2;
    }
    spans
}

pub(crate) fn heading_anchor(text: &str) -> Option<Range<usize>> {
    let end = text.trim_end().len();
    let trimmed = text.get(..end)?;
    if !trimmed.ends_with('}') {
        return None;
    }
    let start = trimmed.rfind("{#")?;
    if start + 3 > trimmed.len() - 1 {
        return None;
    }
    let identifier = trimmed.get(start + 2..trimmed.len() - 1)?;
    if identifier.is_empty()
        || identifier.chars().any(|character| {
            character.is_whitespace()
                || character == '{'
                || character == '}'
                || character == OBJECT_REPLACEMENT
        })
    {
        return None;
    }
    Some(start..trimmed.len())
}

pub(crate) fn project_leaf(
    source: &Leaf,
    heading: bool,
    code: bool,
    catalog: &ReferenceCatalog,
    source_mode: bool,
    is_revealed: impl Fn(usize) -> bool,
) -> LeafProjection {
    let mut events = Vec::new();
    let mut atom_index = 0;
    for (offset, character) in source.text.char_indices() {
        if character != OBJECT_REPLACEMENT {
            continue;
        }
        let atom = source.atoms.get(atom_index).cloned().unwrap_or(Atom {
            src: String::new(),
            alt: String::new(),
            title: None,
            width: None,
            height: None,
        });
        atom_index += 1;
        events.push(LeafEvent::Atom {
            source: offset..offset + character.len_utf8(),
            atom,
        });
    }
    if !source_mode && !code {
        let code_ranges: Vec<Range<usize>> = source
            .marks
            .iter()
            .filter(|span| matches!(span.mark, Mark::Code))
            .map(|span| span.range.clone())
            .collect();
        let mut reference_ordinal = 0usize;
        for (range, raw) in scan_reference_spans(&source.text, &code_ranges) {
            let Some(display) = catalog.display(&raw) else {
                continue;
            };
            let ordinal = reference_ordinal;
            reference_ordinal += 1;
            if is_revealed(ordinal) {
                continue;
            }
            events.push(LeafEvent::Reference {
                source: range,
                raw,
                display: display.name.clone(),
                category: display.category,
                disposition: display.disposition,
                accessibility_label: display.accessible_name(),
                interactive: display.interactive,
                open_hint: display.open_hint.clone(),
                anchor: false,
            });
        }
        if heading && let Some(range) = heading_anchor(&source.text) {
            let raw = source.text.get(range.clone()).unwrap_or("").to_string();
            events.push(LeafEvent::Reference {
                source: range,
                raw: raw.clone(),
                display: raw,
                category: ReferenceCategory::Section,
                disposition: ReferenceDisposition::Valid,
                accessibility_label: String::new(),
                interactive: false,
                open_hint: None,
                anchor: true,
            });
        }
    }
    events.sort_by_key(|event| match event {
        LeafEvent::Atom { source, .. } | LeafEvent::Reference { source, .. } => source.start,
    });

    let mut text = String::with_capacity(source.text.len());
    let mut visual = String::with_capacity(source.text.len());
    let mut objects = Vec::new();
    let mut references = Vec::new();
    let mut cursor = 0;
    for event in events {
        let source_range = match &event {
            LeafEvent::Atom { source, .. } | LeafEvent::Reference { source, .. } => source.clone(),
        };
        if source_range.start < cursor || source_range.end > source.text.len() {
            continue;
        }
        if let Some(plain) = source.text.get(cursor..source_range.start) {
            text.push_str(plain);
            visual.push_str(plain);
        }
        let coordinate_start = text.len();
        text.push(OBJECT_REPLACEMENT);
        let visual_start = visual.len();
        match event {
            LeafEvent::Atom { atom, .. } => {
                visual.push(OBJECT_REPLACEMENT);
                objects.push(ProjectedObject::Atom {
                    coordinate: coordinate_start..text.len(),
                    atom,
                });
            }
            LeafEvent::Reference {
                raw,
                display,
                category,
                disposition,
                accessibility_label,
                interactive,
                open_hint,
                anchor,
                source: source_range,
            } => {
                visual.push_str(&display);
                let reference = ProjectedReference {
                    source: source_range,
                    coordinate: coordinate_start..text.len(),
                    visual: visual_start..visual.len(),
                    raw,
                    display,
                    category,
                    disposition,
                    accessibility_label,
                    interactive,
                    open_hint,
                    anchor,
                };
                objects.push(ProjectedObject::Reference(reference.clone()));
                references.push(reference);
            }
        }
        cursor = source_range.end;
    }
    if let Some(plain) = source.text.get(cursor..) {
        text.push_str(plain);
        visual.push_str(plain);
    }

    let marks = if source_mode || references.is_empty() {
        source.marks.clone()
    } else {
        source
            .marks
            .iter()
            .filter_map(|span| {
                let range = coordinate_range_for_source(&references, &span.range);
                (range.start < range.end).then_some(MarkSpan {
                    range,
                    mark: span.mark.clone(),
                })
            })
            .collect()
    };

    LeafProjection {
        text,
        visual,
        marks,
        objects,
        references,
    }
}

fn source_to_coordinate_offset(references: &[ProjectedReference], offset: usize) -> usize {
    let mut shift = 0isize;
    for reference in references {
        if offset < reference.source.start {
            break;
        }
        if offset < reference.source.end {
            let from_start = offset - reference.source.start;
            let from_end = reference.source.end - offset;
            return if from_start <= from_end {
                reference.coordinate.start
            } else {
                reference.coordinate.end
            };
        }
        shift += reference.coordinate.len() as isize - reference.source.len() as isize;
    }
    (offset as isize + shift).max(0) as usize
}

fn coordinate_to_source_offset(references: &[ProjectedReference], offset: usize) -> usize {
    let mut shift = 0isize;
    for reference in references {
        if offset < reference.coordinate.start {
            break;
        }
        if offset < reference.coordinate.end {
            let from_start = offset - reference.coordinate.start;
            let from_end = reference.coordinate.end - offset;
            return if from_start <= from_end {
                reference.source.start
            } else {
                reference.source.end
            };
        }
        shift += reference.source.len() as isize - reference.coordinate.len() as isize;
    }
    (offset as isize + shift).max(0) as usize
}

fn source_to_visual_offset(references: &[ProjectedReference], offset: usize) -> usize {
    let mut shift = 0isize;
    for reference in references {
        if offset < reference.source.start {
            break;
        }
        if offset < reference.source.end {
            let from_start = offset - reference.source.start;
            let from_end = reference.source.end - offset;
            return if from_start <= from_end {
                reference.visual.start
            } else {
                reference.visual.end
            };
        }
        shift += reference.visual.len() as isize - reference.source.len() as isize;
    }
    (offset as isize + shift).max(0) as usize
}

fn visual_to_source_offset(references: &[ProjectedReference], offset: usize) -> usize {
    let mut shift = 0isize;
    for reference in references {
        if offset < reference.visual.start {
            break;
        }
        if offset < reference.visual.end {
            let from_start = offset - reference.visual.start;
            let from_end = reference.visual.end - offset;
            return if from_start <= from_end {
                reference.source.start
            } else {
                reference.source.end
            };
        }
        shift += reference.source.len() as isize - reference.visual.len() as isize;
    }
    (offset as isize + shift).max(0) as usize
}

fn coordinate_range_for_source(
    references: &[ProjectedReference],
    range: &Range<usize>,
) -> Range<usize> {
    let mut start = source_to_coordinate_offset(references, range.start);
    let mut end = source_to_coordinate_offset(references, range.end);
    for reference in references {
        let overlaps = range.start < reference.source.end && range.end > reference.source.start;
        let collapsed_inside = range.start == range.end
            && range.start > reference.source.start
            && range.start < reference.source.end;
        if overlaps || collapsed_inside {
            start = start.min(reference.coordinate.start);
            end = end.max(reference.coordinate.end);
        }
    }
    start..end
}

fn source_range_for_visual(
    references: &[ProjectedReference],
    range: &Range<usize>,
) -> Range<usize> {
    let mut start = visual_to_source_offset(references, range.start);
    let mut end = visual_to_source_offset(references, range.end);
    for reference in references {
        let overlaps = range.start < reference.visual.end && range.end > reference.visual.start;
        let collapsed_inside = range.start == range.end
            && range.start > reference.visual.start
            && range.start < reference.visual.end;
        if overlaps || collapsed_inside {
            start = start.min(reference.source.start);
            end = end.max(reference.source.end);
        }
    }
    start..end
}

impl LeafProjection {
    pub(crate) fn coordinate_offset_for_source(&self, offset: usize) -> usize {
        source_to_coordinate_offset(&self.references, offset)
    }

    pub(crate) fn source_offset_for_coordinate(&self, offset: usize) -> usize {
        coordinate_to_source_offset(&self.references, offset)
    }

    pub(crate) fn coordinate_range_for_source(&self, range: &Range<usize>) -> Range<usize> {
        coordinate_range_for_source(&self.references, range)
    }

    pub(crate) fn visual_range_for_source(&self, range: &Range<usize>) -> Range<usize> {
        let mut start = source_to_visual_offset(&self.references, range.start);
        let mut end = source_to_visual_offset(&self.references, range.end);
        for reference in &self.references {
            let overlaps = range.start < reference.source.end && range.end > reference.source.start;
            let collapsed_inside = range.start == range.end
                && range.start > reference.source.start
                && range.start < reference.source.end;
            if overlaps || collapsed_inside {
                start = start.min(reference.visual.start);
                end = end.max(reference.visual.end);
            }
        }
        start..end
    }

    pub(crate) fn source_range_for_visual(&self, range: &Range<usize>) -> Range<usize> {
        source_range_for_visual(&self.references, range)
    }

    pub(crate) fn source_range_for_coordinate(&self, range: &Range<usize>) -> Range<usize> {
        let mut start = coordinate_to_source_offset(&self.references, range.start);
        let mut end = coordinate_to_source_offset(&self.references, range.end);
        for reference in &self.references {
            let overlaps =
                range.start < reference.coordinate.end && range.end > reference.coordinate.start;
            let collapsed_inside = range.start == range.end
                && range.start > reference.coordinate.start
                && range.start < reference.coordinate.end;
            if overlaps || collapsed_inside {
                start = start.min(reference.source.start);
                end = end.max(reference.source.end);
            }
        }
        start..end
    }

    pub(crate) fn expand_source_range(&self, range: &Range<usize>) -> Range<usize> {
        let mut start = range.start;
        let mut end = range.end;
        for reference in &self.references {
            let overlaps = range.start < reference.source.end && range.end > reference.source.start;
            let collapsed_inside = range.start == range.end
                && range.start > reference.source.start
                && range.start < reference.source.end;
            if overlaps || collapsed_inside {
                start = start.min(reference.source.start);
                end = end.max(reference.source.end);
            }
        }
        start..end
    }

    pub(crate) fn atomic_step(
        &self,
        offset: usize,
        direction: crate::editing::Direction,
    ) -> Option<usize> {
        for reference in &self.references {
            match direction {
                crate::editing::Direction::Forward => {
                    if offset >= reference.source.start && offset < reference.source.end {
                        return Some(reference.source.end);
                    }
                }
                crate::editing::Direction::Backward => {
                    if offset > reference.source.start && offset <= reference.source.end {
                        return Some(reference.source.start);
                    }
                }
            }
        }
        None
    }

    pub(crate) fn reference_at_coordinate(&self, offset: usize) -> Option<&ProjectedReference> {
        self.references.iter().find(|reference| {
            !reference.anchor
                && offset >= reference.coordinate.start
                && offset < reference.coordinate.end
        })
    }
}

impl SourceDocument {
    pub(crate) fn new(
        original: String,
        blocks: Vec<Block>,
        trailing: String,
        line_ending: LineEnding,
    ) -> SourceDocument {
        let mut document = SourceDocument {
            original,
            blocks,
            trailing,
            line_ending,
            plain: false,
            block_index: HashMap::new(),
        };
        document.reindex();
        document
    }

    pub(crate) fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub(crate) fn index_of(&self, id: BlockId) -> Option<usize> {
        self.block_index.get(&id).copied()
    }

    pub(crate) fn block(&self, id: BlockId) -> Option<&Block> {
        self.block_index
            .get(&id)
            .and_then(|index| self.blocks.get(*index))
    }

    pub(crate) fn leaf(&self, position: Position) -> Option<&Leaf> {
        self.block(position.block)?.content.leaf(position.leaf)
    }

    fn reindex(&mut self) {
        self.block_index.clear();
        self.block_index.reserve(self.blocks.len());
        for (index, block) in self.blocks.iter().enumerate() {
            self.block_index.insert(block.id, index);
        }
    }

    pub(crate) fn splice_blocks(
        &mut self,
        at: usize,
        remove: usize,
        insert: Vec<Block>,
    ) -> Result<Vec<Block>, EditError> {
        if at > self.blocks.len() || at + remove > self.blocks.len() {
            return Err(EditError::InvalidEdit);
        }
        let removed: Vec<Block> = self.blocks.drain(at..at + remove).collect();
        let same_ids = remove == insert.len()
            && removed
                .iter()
                .zip(&insert)
                .all(|(removed, inserted)| removed.id == inserted.id);
        self.blocks.splice(at..at, insert);
        if !same_ids {
            self.reindex();
        }
        Ok(removed)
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
            block.content.has_leaves().then_some(Position {
                block: block.id,
                leaf: 0,
                offset: 0,
            })
        })
    }

    pub(crate) fn last_position(&self) -> Option<Position> {
        self.blocks.iter().rev().find_map(|block| {
            let leaf = block.content.leaf_count().checked_sub(1)?;
            let offset = block.content.leaf(leaf as u32)?.len();
            Some(Position {
                block: block.id,
                leaf: leaf as u32,
                offset,
            })
        })
    }

    pub(crate) fn replace_blocks(
        &mut self,
        at: usize,
        remove: usize,
        mut insert: Vec<Block>,
    ) -> Result<Vec<Block>, EditError> {
        let leading = if at == 0 {
            self.blocks.first().map(|block| block.gap_before.clone())
        } else {
            None
        };
        let inserted = insert.len();
        if let Some(leading) = leading
            && let Some(first) = insert.first_mut()
        {
            first.gap_before = leading;
        }
        let removed = self.splice_blocks(at, remove, insert)?;
        if at == 0
            && remove == 0
            && inserted > 0
            && let Some(kept) = self.blocks.get_mut(inserted)
        {
            kept.gap_before = Arc::from(self.line_ending.double());
        }
        Ok(removed)
    }

    pub(crate) fn reassemble(
        &self,
        write_edited: impl Fn(&BlockContent) -> Result<String, EditError>,
    ) -> Result<String, EditError> {
        crate::contracts::record_full_reassemble();
        let leading = self
            .blocks
            .first()
            .map(|block| block.gap_before.as_ref())
            .unwrap_or("");
        let mut output = String::with_capacity(self.original.len());
        let mut emitted = false;
        for block in &self.blocks {
            if block.is_empty_paragraph() {
                continue;
            }
            output.push_str(if emitted {
                block.gap_before.as_ref()
            } else {
                leading
            });
            if block.is_pristine() {
                let range = block.source.clone().ok_or(EditError::InvalidEdit)?;
                output.push_str(self.original.get(range).ok_or(EditError::InvalidEdit)?);
            } else if let Some(cached) = &block.serialized_cache {
                output.push_str(&cached.text);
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
                block.content(),
                BlockContent::Opaque(Opaque {
                    reason: OpaqueReason::LegacyTable,
                    ..
                })
            )
        })
    }

    pub(crate) fn ensure_editable_leaf(&mut self) -> Result<(), EditError> {
        if self.blocks.iter().all(|block| !block.content.has_leaves()) {
            let gap_before = if self.blocks.is_empty() {
                String::new()
            } else {
                self.line_ending.double().to_string()
            };
            self.replace_blocks(
                self.blocks.len(),
                0,
                vec![Block::new(
                    BlockContent::Paragraph(Leaf::default()),
                    gap_before,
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
    fn projection_replaces_reference_with_one_atom() {
        let source = Leaf {
            text: "甲 @{linxiao} 乙".to_string(),
            ..Leaf::default()
        };
        let catalog = ReferenceCatalog::from_spans([crate::contracts::ReferenceSpan::new(
            "@{linxiao}",
            crate::contracts::ReferenceDisplay::new("林霄"),
        )]);
        let projection = project_leaf(&source, false, false, &catalog, false, |_| false);
        assert_eq!(projection.text, "甲 \u{FFFC} 乙");
        assert_eq!(projection.visual, "甲 林霄 乙");
        assert_eq!(projection.references.len(), 1);
        assert_eq!(projection.references[0].source, 4..14);
        assert_eq!(projection.expand_source_range(&(5..6)), 4..14);
        assert_eq!(projection.expand_source_range(&(3..5)), 3..14);
        assert_eq!(projection.coordinate_range_for_source(&(4..14)), 4..7);
        assert_eq!(projection.source_range_for_visual(&(4..10)), 4..14);
    }

    #[test]
    fn heading_anchor_projects_to_one_atom() {
        let source = Leaf {
            text: "客栈初遇 {#s01}".to_string(),
            ..Leaf::default()
        };
        let projection = project_leaf(
            &source,
            true,
            false,
            &ReferenceCatalog::default(),
            false,
            |_| false,
        );
        assert_eq!(projection.text, "客栈初遇 \u{FFFC}");
        assert_eq!(projection.references.len(), 1);
        assert!(projection.references[0].anchor);
        assert_eq!(projection.references[0].source, 13..19);
    }

    #[test]
    fn replace_blocks_moves_leading_gap_to_new_first_block() {
        let mut document = SourceDocument::new(
            "lead\n\none\n\ntwo\n".to_string(),
            vec![
                Block::new(BlockContent::Paragraph(leaf("one")), "lead\n\n".to_string()),
                Block::new(BlockContent::Paragraph(leaf("two")), "\n\n".to_string()),
            ],
            "\n".to_string(),
            LineEnding::Lf,
        );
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
        assert_eq!(document.blocks[0].gap_before.as_ref(), "lead\n\n");
        assert_eq!(document.blocks[1].gap_before.as_ref(), "\n\n");
        assert_eq!(document.blocks[2].gap_before.as_ref(), "\n\n");
    }

    #[test]
    fn block_index_tracks_splices_and_lookups() {
        let mut document = crate::parse::parse_document("a\n\nb\n\nc\n").expect("document parses");
        let ids: Vec<BlockId> = document.blocks.iter().map(|block| block.id).collect();
        for (index, id) in ids.iter().enumerate() {
            assert_eq!(document.index_of(*id), Some(index));
            assert_eq!(document.block(*id).map(|block| block.id), Some(*id));
        }
        let inserted = Block::new(BlockContent::Paragraph(leaf("x")), "\n\n".to_string());
        let inserted_id = inserted.id;
        document
            .replace_blocks(1, 1, vec![inserted])
            .expect("replace works");
        assert_eq!(document.index_of(ids[0]), Some(0));
        assert_eq!(document.index_of(ids[1]), None);
        assert_eq!(document.index_of(inserted_id), Some(1));
        assert_eq!(document.index_of(ids[2]), Some(2));
        assert_eq!(document.blocks.len(), 3);
        let removed = document
            .splice_blocks(0, 1, Vec::new())
            .expect("splice works");
        assert_eq!(removed.len(), 1);
        assert_eq!(document.index_of(ids[0]), None);
        assert_eq!(document.index_of(inserted_id), Some(0));
        assert_eq!(document.index_of(ids[2]), Some(1));
    }

    #[test]
    fn direct_leaf_lookup_matches_allocated_leaves() {
        let document = crate::parse::parse_document("a\n\n- b\n- c\n").expect("document parses");
        for block in &document.blocks {
            let leaves = block.content.leaves();
            for (index, leaf) in leaves.iter().enumerate() {
                assert_eq!(
                    block
                        .content
                        .leaf(index as u32)
                        .map(|found| found.text.as_str()),
                    Some(leaf.text.as_str())
                );
            }
            assert!(block.content.leaf(leaves.len() as u32).is_none());
            assert_eq!(block.content.leaf_count(), leaves.len());
        }
    }
}
