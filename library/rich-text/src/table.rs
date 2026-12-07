use crate::contracts::EditError;
use crate::document::{BlockId, Position, Selection, SourceDocument, TableGrid};
use crate::editing::Transaction;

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

pub(crate) fn parse_table_html(_raw: &str) -> Result<TableGrid, EditError> {
    Err(EditError::UnsupportedStructure)
}

pub(crate) fn write_table_html(_grid: &TableGrid) -> Result<String, EditError> {
    Err(EditError::UnsupportedStructure)
}

pub(crate) fn table_map(_grid: &TableGrid) -> Result<TableMap, EditError> {
    Err(EditError::InvalidEdit)
}

pub(crate) fn cell_selection(
    _document: &SourceDocument,
    _selection: &Selection,
) -> Option<(BlockId, Vec<u32>)> {
    None
}

pub(crate) fn tab_target(
    _document: &SourceDocument,
    _selection: &Selection,
    _forward: bool,
) -> Option<TabTarget> {
    None
}

pub(crate) fn plan_table_operation(
    _document: &SourceDocument,
    _selection: &Selection,
    _operation: TableOperation,
) -> Result<Transaction, EditError> {
    Err(EditError::InvalidEdit)
}
