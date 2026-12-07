use crate::contracts::EditError;
use crate::document::{
    Align, Block, BlockContent, BlockId, Mark, Position, Selection, SourceDocument,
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
pub(crate) struct Transaction {
    pub(crate) at: usize,
    pub(crate) removed: Vec<Block>,
    pub(crate) inserted: Vec<Block>,
    pub(crate) selection_before: Selection,
    pub(crate) selection_after: Selection,
}

pub(crate) fn plan(
    _document: &SourceDocument,
    _selection: &Selection,
    _stored_marks: Option<&[Mark]>,
    _operation: EditOperation,
) -> Result<Transaction, EditError> {
    Err(EditError::InvalidEdit)
}

pub(crate) fn apply(
    _document: &mut SourceDocument,
    _transaction: &Transaction,
    _forward: bool,
) -> Result<(), EditError> {
    Err(EditError::InvalidEdit)
}

pub(crate) fn move_position(
    _document: &SourceDocument,
    _position: Position,
    _direction: Direction,
    _granularity: Granularity,
) -> Position {
    _position
}

pub(crate) fn word_selection(_document: &SourceDocument, position: Position) -> Selection {
    Selection::caret(position)
}

pub(crate) fn selection_ranges(
    _document: &SourceDocument,
    _selection: &Selection,
) -> Vec<(BlockId, u32, std::ops::Range<usize>)> {
    Vec::new()
}

pub(crate) fn selected_text(_document: &SourceDocument, _selection: &Selection) -> String {
    String::new()
}
