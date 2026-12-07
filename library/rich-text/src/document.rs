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
    pub(crate) fn plain(_text: &str) -> Leaf {
        Leaf::default()
    }

    pub(crate) fn len(&self) -> usize {
        self.text.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn marks_at(&self, _offset: usize) -> Vec<Mark> {
        Vec::new()
    }

    pub(crate) fn slice(&self, _range: std::ops::Range<usize>) -> Result<Leaf, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn splice(
        &mut self,
        _range: std::ops::Range<usize>,
        _insert: Leaf,
    ) -> Result<(), EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn set_mark(
        &mut self,
        _range: std::ops::Range<usize>,
        _mark: Mark,
        _enabled: bool,
    ) -> Result<(), EditError> {
        Err(EditError::InvalidEdit)
    }
}

impl BlockContent {
    pub(crate) fn leaves(&self) -> Vec<&Leaf> {
        Vec::new()
    }

    pub(crate) fn leaf_mut(&mut self, _index: u32) -> Option<&mut Leaf> {
        None
    }
}

impl Block {
    pub(crate) fn new(_content: BlockContent, _gap_before: String) -> Block {
        Block {
            id: BlockId::next(),
            gap_before: String::new(),
            source: None,
            baseline: None,
            content: BlockContent::Paragraph(Leaf::default()),
        }
    }

    pub(crate) fn with_content(&self, _content: BlockContent) -> Block {
        self.clone()
    }

    pub(crate) fn is_pristine(&self) -> bool {
        false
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
    pub(crate) fn index_of(&self, _id: BlockId) -> Option<usize> {
        None
    }

    pub(crate) fn block(&self, _id: BlockId) -> Option<&Block> {
        None
    }

    pub(crate) fn leaf(&self, _position: Position) -> Option<&Leaf> {
        None
    }

    pub(crate) fn compare(&self, _left: Position, _right: Position) -> Option<Ordering> {
        None
    }

    pub(crate) fn ordered(&self, _selection: &Selection) -> Option<(Position, Position)> {
        None
    }

    pub(crate) fn first_position(&self) -> Option<Position> {
        None
    }

    pub(crate) fn replace_blocks(
        &mut self,
        _at: usize,
        _remove: usize,
        _insert: Vec<Block>,
    ) -> Result<Vec<Block>, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn reassemble(
        &self,
        _write_edited: impl Fn(&BlockContent) -> Result<String, EditError>,
    ) -> Result<String, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn has_legacy_table(&self) -> bool {
        false
    }

    pub(crate) fn ensure_editable_leaf(&mut self) {}
}
